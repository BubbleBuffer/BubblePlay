#Requires -Version 5.1
<#
.SYNOPSIS
    The per-user layout of setup-tray.ps1: program files in %LOCALAPPDATA%\Programs\BubblePlay, nothing elevated.
    Dot-sourced in the normal desktop session only; the elevated machine phase never loads it.
.DESCRIPTION
    The package goes through the same checks as the protected install: the sources are checked and hashed while
    they are copied into a private staging folder, the release inventory (and the installer's manifest hash) is
    compared with what was really copied, and the staged files are hashed again right before they are used. The
    admin agent and the secure helper are not installed. The staged folder becomes the install folder by rename.

    Switching from a protected install first removes that (one administrator prompt, run from the protected
    uninstall script that is already in Program Files). The staged copy is ready by then, so a declined prompt
    changes nothing and the running tray goes on. Admin mode is switched off before the prompt, never after.
    The user data folder is not touched in either direction, so pairings, keys, settings and autostart stay.
#>

$script:machinePartRemoved = $false
function Test-MachinePart { Test-Path -LiteralPath $MachineDir }

# The staged files are what the package said they were: hash every file again against the staged manifest, whose own
# hash was fixed when it was written. A file swapped in between (or by the CI tamper switch) stops the install.
function Assert-StageIntact($Stage) {
    $bytes = [IO.File]::ReadAllBytes((Join-Path $Stage.Dir 'stage-manifest.txt'))
    if ((Get-BytesSha256 $bytes) -ne $Stage.ManifestSha256) { throw 'The staged package changed after it was prepared; nothing was installed.' }
    foreach ($line in [Text.Encoding]::UTF8.GetString($bytes).Split("`n")) {
        if (-not $line) { continue }
        $part = $line.Split("`t")
        $path = Join-Path $Stage.Dir $part[2]
        Assert-NoReparse $path
        if ((Get-Sha256 $path) -ine $part[0]) { throw "A staged file does not match its hash: $($part[2]). Nothing was installed." }
    }
}

# The protected install goes with one prompt, run from the protected uninstall script (its own checks run again in
# the elevated child). Admin mode is switched off first through the task the user may run: a declined prompt then
# leaves Admin mode off, which is the direction the user asked for.
function Remove-MachinePart {
    $script = Join-Path $MachineDir 'uninstall-tray.ps1'
    Assert-ProtectedFiles
    if (-not (Test-Path -LiteralPath $script -PathType Leaf)) { throw 'The protected uninstaller is missing; run the installer again.' }
    if (-not $PSCmdlet.ShouldProcess($MachineDir, 'Remove the protected install (one administrator prompt)')) {
        Add-Step 'machine-part' 'planned' "Remove $MachineDir, its tasks and policy (one administrator prompt)."
        return
    }
    if (Test-Task $AdminModeOffTaskName) { [void](Invoke-Schtasks @('/run', '/tn', "$TaskPath$AdminModeOffTaskName")) }
    $sessionMessage = 'A BubblePlay session is active. The install is unchanged and Admin mode is off; end the session and install again.'
    # The prompt can stay open for minutes. A protected script that knows the switch asks again once elevated, before it
    # removes anything; an older one does not, so the session is asked again here, right before the prompt.
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$script`"", '-MachinePhase')
    $knowsGuard = $false
    try { $knowsGuard = (Get-Command -Name $script -CommandType ExternalScript -ErrorAction Stop).Parameters.ContainsKey('RefuseIfSessionActive') }
    catch { Write-Verbose 'The protected uninstaller could not be inspected.' }
    if ($knowsGuard) { $arguments += '-RefuseIfSessionActive' }
    elseif (Test-SessionActive) { throw $sessionMessage }
    $child = Start-ElevatedPowerShell $arguments 'remove the protected install'
    if ($child.ExitCode -eq 12) { throw $sessionMessage }
    if ($child.ExitCode -ne 0) { throw "Removing the protected install failed (exit code $($child.ExitCode)). Run the installer again." }
    $script:machinePartRemoved = $true
    Add-Step 'machine-part' 'done' "Removed $MachineDir and its tasks."
}

# Stage, verify, (remove the protected part), then swap the staged folder in for the install folder.
function Install-UserFiles([hashtable]$Sources) {
    $stage = New-StagedPackage $Sources $PSScriptRoot $ExpectedManifestSha256
    $placed = $false
    try {
        Assert-StageIntact $stage
        foreach ($name in @('stage-manifest.txt') + $PrivilegedBinaries) { Remove-Item -LiteralPath (Join-Path $stage.Dir $name) -Force -ErrorAction SilentlyContinue }
        if (Test-MachinePart) { Remove-MachinePart }
        if (-not $PSCmdlet.ShouldProcess($InstallDir, 'Replace the per-user program folder with the verified package')) { return }
        # Another session may have started while the prompt was open. After the protected part is gone the install
        # must finish, or the PC is left without a program; before that it is refused with nothing changed.
        if (-not $script:machinePartRemoved -and -not $IsWhatIf -and (Test-SessionActive)) { throw 'A BubblePlay session is active. Nothing was changed; end the session and install again.' }
        Stop-RunningTray
        $parent = Split-Path -Parent $InstallDir
        [void][IO.Directory]::CreateDirectory($parent)
        Assert-NoReparse $InstallDir
        foreach ($left in @(Get-ChildItem -LiteralPath $parent -Directory -Filter 'BubblePlay.old-*' -Force -ErrorAction SilentlyContinue)) {
            try { Remove-SafeTree $left.FullName } catch { Write-Verbose "Could not remove $($left.FullName)." }
        }
        $old = $null
        if (Test-Path -LiteralPath $InstallDir) {
            $old = "$InstallDir.old-$([Guid]::NewGuid().ToString('N').Substring(0, 8))"
            Move-Item -LiteralPath $InstallDir -Destination $old
        }
        try { Move-Item -LiteralPath $stage.Dir -Destination $InstallDir; $placed = $true }
        catch { if ($old) { Move-Item -LiteralPath $old -Destination $InstallDir }; throw }
        if ($old) { try { Remove-SafeTree $old } catch { Write-Warning "The previous program folder could not be removed ($old); it goes at the next setup." } }
        Add-Step 'program-files' 'done' "Installed the package in $InstallDir (no administrator rights used)."
    }
    finally { if (-not $placed) { Remove-SafeTree $stage.Dir } }
}

function Invoke-UserModeSetup {
    $existingUserInstall = Test-UserInstallExists
    if ((Update-HostConfig) -eq 'machine') { throw 'The legacy service config is unreadable as this user. Supply -WorkerUrl and -Token; elevation never reads or writes user configuration.' }
    $sources = $null
    try { $sources = Get-PackageSources }
    catch { if ($IsWhatIf) { Add-Step 'package' 'blocked' $_.Exception.Message } else { throw } }
    $script:trayWasRunning = [bool](Get-Process bubbleplay_tray -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Test-InstalledTrayPath $_.Path) })
    if ($sources) {
        if (-not $IsWhatIf -and (Test-SessionActive)) { throw 'A BubblePlay session is active. Nothing was changed; end the session and install again.' }
        Install-UserFiles $sources
    }
    Set-UserRegistration $existingUserInstall
    foreach ($staleName in 'elevated-runner.json', 'update-state.json') {
        $stale = Join-Path $DataDir $staleName
        if ((Test-Path -LiteralPath $stale) -and $PSCmdlet.ShouldProcess($stale, 'Delete stale legacy state')) { Remove-Item -LiteralPath $stale -Force }
    }
    Start-Tray
}
