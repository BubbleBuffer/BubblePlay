#Requires -Version 5.1
<#
.SYNOPSIS
    The elevated half of a protected install or update: replace the program files, check the new version, and put the
    old one back when it cannot be set up or does not come online. Dot-sourced by setup-tray.ps1 only in the administrator phase that runs
    from the verified admin-only copy.
.DESCRIPTION
    Nothing here reads a file of the user. The only things taken from the user's session are whether the two session
    mutexes and the tray's online mutex exist: the first two delay the install, the last one decides between keeping
    and rolling back. Backups lie beside the replaced files below Program Files and go when the new version is kept.
#>

# Replaces the program files once no session runs, registers them through the protected copy and confirms the result.
function Invoke-MachineInstall([hashtable]$Sources) {
    $online = Wait-SessionEnd
    $previous = Get-PreviousVersion $online
    Stop-AgentProcesses
    if (-not $AppOnly) { Remove-BubblePlayServices }
    $swaps = Install-MachineFiles $Sources
    if ($IsWhatIf) { return }
    $parameters = @{}
    if ($SkipAgent) { $parameters.SkipAgent = $true }
    if ($KeepServices) { $parameters.KeepServices = $true }
    if ($AppOnly) { $parameters.AppOnly = $true }
    if ($AdminMode) { $parameters.AdminMode = $true }
    # From here on the files are the new version's. Whatever fails before it is confirmed brings the old version back:
    # a PC that is left with the incomplete marker does not start BubblePlay, and nobody could reach it. Without a
    # working previous version, or with nothing replaced, there is nothing to go back to and the failure stands.
    $canRestore = $previous -and @($swaps).Count
    try {
        Invoke-ProtectedRegistration $parameters
        Clear-InstallIncomplete
        if ($canRestore -and -not $AppOnly -and (Test-TrayStartWanted)) { Confirm-NewVersion $previous }
    }
    catch {
        if (-not $canRestore) { throw }
        $reason = $_.Exception.Message
        if ($reason -cne (Get-SetupOutcomeText 'offline')) { $reason = "The new version could not be set up ($reason)." }
        Restore-PreviousVersion $previous $swaps $reason
    }
    Remove-InstallLeftovers
    Remove-ObsoleteBinaries @($Sources.Keys)
}

# Runs the registration steps of the setup script that is in Program Files now, whichever version that is.
function Invoke-ProtectedRegistration([hashtable]$Parameters) {
    & (Join-Path $MachineDir 'setup-tray.ps1') -MachinePhase -ProtectedPhase -SourceDir $MachineDir -NoLaunch @Parameters
}

function Test-InstalledProcess([string]$Name) {
    $path = Join-Path $MachineDir "$Name.exe"
    return @(Get-Process $Name -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Test-SamePath $_.Path $path) }).Count -gt 0
}

function Get-AdminModeValue {
    $base = Open-AdminModeRegistry
    try {
        $key = $base.OpenSubKey($AdminModeRegistryPath, $false)
        if ($null -eq $key) { return 0 }
        try { return [int]$key.GetValue('AdminMode', 0) } finally { $key.Dispose() }
    }
    finally { $base.Dispose() }
}

# What a rollback has to bring back, read before anything is stopped. $null without a complete protected install.
function Get-PreviousVersion([bool]$Online) {
    foreach ($name in 'bubbleplay_tray.exe', 'setup-tray.ps1') { if (-not (Test-Path -LiteralPath (Join-Path $MachineDir $name) -PathType Leaf)) { return $null } }
    if (Test-Path -LiteralPath (Get-InstallMarkerPath)) { return $null }
    return @{
        Online    = $Online
        HostRan   = Test-InstalledProcess 'bubbleplay-host'
        HadAgent  = Test-Path -LiteralPath $AgentExe -PathType Leaf
        AdminMode = Get-AdminModeValue
    }
}

# Not with -NoLaunch, and not beside a per-user tray that still runs (a switch to Admin mode approved inside a session).
function Test-TrayStartWanted {
    $session = (Get-Process -Id $PID).SessionId
    return -not $NoLaunch -and -not (Get-Process bubbleplay_tray -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $session })
}

# The logon task runs the tray as the signed-in user, not elevated. It is asked again while no tray runs, because it
# ignores a start as long as it still counts the tray that was just stopped as running.
function Start-InstalledTray {
    for ($i = 0; $i -lt 30 -and -not (Test-InstalledProcess 'bubbleplay_tray'); $i++) {
        if ($i % 10 -eq 0) { [void](Invoke-Schtasks @('/run', '/tn', "$TaskPath$LogonTaskName")) }
        Start-Sleep -Milliseconds 500
    }
}

# Starts the new version and keeps it when its host registers with the relay. Otherwise it fails, and so is taken back,
# if the old version was online before, or if the new one is not even running; an old version that cannot say whether it was online,
# or was not, proves nothing about the new one, which then stays with a note for the log.
function Confirm-NewVersion([hashtable]$Previous) {
    $limitSeconds = 180; $steadySeconds = 10
    Start-InstalledTray
    $clock = [Diagnostics.Stopwatch]::StartNew(); $since = $null
    while ($true) {
        $now = $clock.Elapsed.TotalSeconds
        if (Test-NamedMutex 'Local\BubblePlay.Tray.RelayOnline') {
            if ($null -eq $since) { $since = $now }
            if ($now - $since -ge $steadySeconds) { Add-Step 'online' 'done' 'The new version is online.'; return }
        }
        else {
            $since = $null
            if ($now -ge $limitSeconds) { break }
        }
        Start-Sleep -Seconds 1
    }
    # A PC that only views others, or has no relay configured, has no host to miss.
    $running = (Test-InstalledProcess 'bubbleplay_tray') -and (-not $Previous.HostRan -or (Test-InstalledProcess 'bubbleplay-host'))
    if ($running -and -not $Previous.Online) { Set-SetupFailureNote (Get-SetupOutcomeText 'unconfirmed'); return }
    throw (Get-SetupOutcomeText 'offline')
}

# Puts the old version back, starts it, and always ends in an error that says why and what runs now. The marker stays
# only when the files are not the old ones or are not protected; an old version that is complete starts even when its
# own registration fails, so that the PC stays reachable.
function Restore-PreviousVersion([hashtable]$Previous, $Swaps, [string]$Reason) {
    Stop-AgentProcesses
    Set-InstallIncomplete 'restoring' 'the previous version is being put back; setup did not finish'
    $unrestored = @(Restore-Swaps $Swaps)
    $text = $null
    if ($unrestored.Count) { $text = "the previous installation is only partly back; these files could not be restored: $($unrestored -join '; ')" }
    else { try { Assert-ProtectedFiles } catch { $text = "the previous files are back but did not pass the check of the install folder: $($_.Exception.Message)" } }
    if ($text) {
        Set-InstallIncomplete 'restore-failed' $text
        throw "$Reason Also, $text. BubblePlay will not start until setup is run again."
    }
    # The old version registers its own helpers, tasks and policy, as its own setup would.
    $parameters = @{}
    if (-not $Previous.HadAgent) { $parameters.SkipAgent = $true }
    if ($KeepServices) { $parameters.KeepServices = $true }
    if ($AppOnly) { $parameters.AppOnly = $true }
    $problems = @()
    try { Invoke-ProtectedRegistration $parameters } catch { $problems += $_.Exception.Message }
    try { if ($Previous.AdminMode -ne 1 -and (Get-AdminModeValue) -eq 1) { Disable-AdminMode } } catch { $problems += $_.Exception.Message }
    Clear-InstallIncomplete
    if (Test-TrayStartWanted) { Start-InstalledTray }
    $text = "$Reason The previous version is back."
    if ($problems.Count) { $text += " Its registration did not finish ($($problems -join '; ')); run setup again." }
    throw $text
}

function Disable-AdminMode {
    $base = Open-AdminModeRegistry
    try {
        $key = $base.OpenSubKey($AdminModeRegistryPath, $true)
        try { $key.SetValue('AdminMode', 0, [Microsoft.Win32.RegistryValueKind]::DWord) } finally { $key.Dispose() }
    }
    finally { $base.Dispose() }
}

# Records one change to the install folder and moves the file that is there now to a backup beside it.
function Add-Swap([Collections.Generic.List[object]]$Swaps, [string]$Target) {
    $swap = [pscustomobject]@{ Target = $Target; Backup = $null; Placed = $false }
    $Swaps.Add($swap)
    if (Test-Path -LiteralPath $Target) {
        $swap.Backup = Join-Path (Split-Path -Parent $Target) ('.previous-' + [Guid]::NewGuid().ToString('N') + '.tmp')
        Move-Item -LiteralPath $Target -Destination $swap.Backup
    }
    return $swap
}

# Initial trusted bootstrap only: after this returns no elevated code reads a
# source package or a user directory. All registration uses protected copies.
function Install-MachineFiles([hashtable]$Sources) {
    Assert-FixedInstallPath
    if (-not $PSCmdlet.ShouldProcess($MachineDir, 'Copy and verify the selected program package with inherited Program Files permissions')) { return }
    $findings = Get-UnsafeAclFindings $ProgramFilesRoot
    if ($findings.Count) { throw "Unsafe Program Files directory: $($findings -join '; ')" }
    if (Test-Path -LiteralPath $MachineDir) { Assert-ProtectedFiles }
    else { New-Item -ItemType Directory -Path $MachineDir | Out-Null; Reset-ToInheritedAcl $MachineDir }
    $hashes = @{}
    foreach ($relative in $Sources.Keys) { $hashes[$relative] = Get-Sha256 $Sources[$relative] }
    # Replace the package as a unit. Everything is staged and verified beside its target first; only then
    # is each file swapped in, keeping the old file beside it. On any failure the old files are put back, so a
    # failed update leaves the previous installation intact, never a half-copied one. On success the swaps are
    # returned with their backups, which stay until the new version is confirmed (Remove-InstallLeftovers).
    $staged = @{}; $swaps = [Collections.Generic.List[object]]::new()
    try {
        foreach ($relative in $Sources.Keys) {
            $target = Join-Path $MachineDir $relative
            Assert-NoReparse $target
            $directory = Split-Path -Parent $target
            if (-not (Test-Path -LiteralPath $directory)) { [void][IO.Directory]::CreateDirectory($directory) }
            $parent = $directory
            while ($parent.Length -ge $MachineDir.Length) {
                Assert-NoReparse $parent
                Reset-ToInheritedAcl $parent
                if (Test-SamePath $parent $MachineDir) { break }
                $parent = [IO.Path]::GetDirectoryName($parent)
            }
            if (Test-SamePath $Sources[$relative] $target) { continue }
            if ((Get-Sha256OrNull $target) -eq $hashes[$relative]) { Reset-ToInheritedAcl $target; continue }
            # .NET File.Copy copies bytes into a new object; it does not import permissive source ACLs.
            $temporary = Join-Path $directory ('.install-' + [Guid]::NewGuid().ToString('N') + '.tmp')
            $staged[$relative] = $temporary
            [IO.File]::Copy($Sources[$relative], $temporary, $false)
            Reset-ToInheritedAcl $temporary
            if ((Get-Sha256 $temporary) -ne $hashes[$relative]) { throw "Package changed while copying $relative." }
        }
        if ($staged.Count) { Set-InstallIncomplete 'installing' 'files are being replaced; setup did not finish' }
        foreach ($relative in @($staged.Keys)) {
            $target = Join-Path $MachineDir $relative
            $swap = Add-Swap $swaps $target
            Move-Item -LiteralPath $staged[$relative] -Destination $target
            $swap.Placed = $true
            $staged.Remove($relative)
            if ((Get-Sha256 $target) -ne $hashes[$relative]) { throw "Hash mismatch after copying $relative." }
        }
        foreach ($relative in $Sources.Keys) {
            $target = Join-Path $MachineDir $relative
            Reset-ToInheritedAcl $target
            if ((Get-Sha256 $target) -ne $hashes[$relative]) { throw "Hash mismatch after copying $relative." }
        }
        if ($Sources.ContainsKey('bubbleplay_app.exe')) {
            $appManifest = Join-Path $MachineDir 'app-files.json'
            $appFiles = @($Sources.Keys | Where-Object { Test-AppPayloadPath $_ } | Sort-Object)
            if (Test-Path -LiteralPath $appManifest -PathType Leaf) {
                # The old inventory is already protected and ACL-checked. Corrupt
                # inventories own nothing; never guess which files may be deleted.
                $old = $null
                try { $old = Get-Content -LiteralPath $appManifest -Raw | ConvertFrom-Json } catch { Write-Warning 'Ignoring unreadable protected app inventory.' }
                if ($old -and $old.PSObject.Properties['files']) {
                    foreach ($file in @($old.files)) {
                        $relative = ([string]$file.path).Replace('/', '\')
                        if ((Test-AppPayloadPath $relative) -and $appFiles -notcontains $relative) {
                            $path = Join-Path $MachineDir $relative
                            Assert-NoReparse $path
                            if (Test-Path -LiteralPath $path -PathType Leaf) { [void](Add-Swap $swaps $path) }
                        }
                    }
                }
            }
            $files = @($appFiles | ForEach-Object { [ordered]@{ path = $_; sha256 = $hashes[$_] } })
            $inventory = [ordered]@{ version = 1; files = $files } | ConvertTo-Json -Depth 4
            if (-not (Test-Path -LiteralPath $appManifest -PathType Leaf) -or [IO.File]::ReadAllText($appManifest) -cne $inventory) {
                $swap = Add-Swap $swaps $appManifest
                [IO.File]::WriteAllText($appManifest, $inventory, [Text.UTF8Encoding]::new($false))
                $swap.Placed = $true
                Reset-ToInheritedAcl $appManifest
            }
        }
        Assert-ProtectedFiles
    }
    catch {
        $failure = $_.Exception.Message
        $unrestored = @(Restore-Swaps $swaps)
        if ($unrestored.Count) {
            $text = "the previous installation is only partly back; these files could not be restored: $($unrestored -join '; ')"
            Set-InstallIncomplete 'restore-failed' $text
            throw "Installing the package failed ($failure) and $text. BubblePlay will not start until setup is run again."
        }
        Clear-InstallIncomplete; Set-SetupFailureNote $failure
        throw "Installing the package failed and the previous installation was restored: $failure"
    }
    finally { foreach ($temporary in $staged.Values) { Remove-Item -LiteralPath $temporary -Force -ErrorAction SilentlyContinue } }
    return , $swaps.ToArray()
}
