#Requires -Version 5.1
<#
.SYNOPSIS
    Unelevated half of setup-tray.ps1: user configuration, HKCU/shortcut registration, tray stop/start,
    legacy per-user cleanup and the receipt. Dot-sourced by setup-tray.ps1 in the normal desktop session only;
    the elevated machine phase never loads it and never reads or writes user data.
#>

# The relay address rules (what a person may type, the stored wss://host/host-ws form).
. (Join-Path $PSScriptRoot 'setup-relay.ps1')

function ConvertFrom-Hex([string]$Hex) {
    $Hex = $Hex.Trim()
    if ($Hex.Length % 2 -ne 0) { throw 'DPAPI hex has odd length.' }
    $bytes = New-Object byte[] ($Hex.Length / 2)
    for ($i = 0; $i -lt $bytes.Length; $i++) { $bytes[$i] = [Convert]::ToByte($Hex.Substring($i * 2, 2), 16) }
    return , $bytes
}

function Unprotect-Hex([string]$Hex) {
    if (-not $Hex) { return $null }
    $script:LegacyUserProtection = $false
    try {
        $plain = [Security.Cryptography.ProtectedData]::Unprotect((ConvertFrom-Hex $Hex),
            [Text.Encoding]::UTF8.GetBytes('BubblePlay.Host.DPAPI.v1'), [Security.Cryptography.DataProtectionScope]::CurrentUser)
    }
    catch {
        $plain = [Security.Cryptography.ProtectedData]::Unprotect((ConvertFrom-Hex $Hex), $null,
            [Security.Cryptography.DataProtectionScope]::CurrentUser)
        $script:LegacyUserProtection = $true
    }
    try { return [Text.Encoding]::UTF8.GetString($plain) } finally { [Array]::Clear($plain, 0, $plain.Length) }
}

function Protect-UserHex([string]$Plain) {
    if (-not $Plain) { return $null }
    $bytes = [Text.Encoding]::UTF8.GetBytes($Plain)
    try {
        return ConvertTo-Hex ([Security.Cryptography.ProtectedData]::Protect($bytes, [Text.Encoding]::UTF8.GetBytes('BubblePlay.Host.DPAPI.v1'),
                [Security.Cryptography.DataProtectionScope]::CurrentUser))
    }
    finally { [Array]::Clear($bytes, 0, $bytes.Length) }
}

function ConvertFrom-Secure([Security.SecureString]$Secret) {
    if ($null -eq $Secret) { return $null }
    $pointer = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($Secret)
    try { return [Runtime.InteropServices.Marshal]::PtrToStringBSTR($pointer) }
    finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($pointer) }
}

# --- Configuration ----------------------------------------------------------------
function Get-ServiceConfig {
    $path = Join-Path $ServiceDataDir 'transport.json'
    $visible = $false
    try { $visible = Test-Path -LiteralPath $path -PathType Leaf } catch { }
    if (-not $visible) {
        # Non-elevated, the service ACL can hide the file; report it as unreadable.
        if (-not $IsElevated -and (Test-Path -LiteralPath $ServiceDataDir)) {
            return [pscustomobject]@{ Path = $path; Readable = $false; Error = 'not visible without elevation' }
        }
        return $null
    }
    try { $json = Get-Content -Raw -LiteralPath $path | ConvertFrom-Json }
    catch { return [pscustomobject]@{ Path = $path; Readable = $false; Error = $_.Exception.Message } }
    $unprotect = {
        param([string]$Hex)
        if (-not $Hex) { return $null }
        try {
            $plain = [Security.Cryptography.ProtectedData]::Unprotect((ConvertFrom-Hex $Hex),
                [Text.Encoding]::UTF8.GetBytes('BubblePlay.Host.DPAPI.v1'), [Security.Cryptography.DataProtectionScope]::LocalMachine)
        }
        catch {
            $plain = [Security.Cryptography.ProtectedData]::Unprotect((ConvertFrom-Hex $Hex), $null,
                [Security.Cryptography.DataProtectionScope]::LocalMachine)
        }
        try { [Text.Encoding]::UTF8.GetString($plain) } finally { [Array]::Clear($plain, 0, $plain.Length) }
    }
    return [pscustomobject]@{
        Path     = $path
        Readable = $true
        Worker   = [string]$json.worker
        Token    = & $unprotect ([string]$json.tokenDpapiHex)
    }
}

function Get-ExistingHostConfig {
    if (-not (Test-Path -LiteralPath $HostConfigPath -PathType Leaf)) { return $null }
    try {
        $json = Get-Content -Raw -LiteralPath $HostConfigPath | ConvertFrom-Json
        $monitorValue = if ($json.PSObject.Properties['monitor']) { $json.monitor } else { $null }
        $decodedToken = Unprotect-Hex ([string]$json.tokenDpapiHex)
        return [pscustomobject]@{
            Worker  = [string]$json.worker
            Token   = $decodedToken
            Monitor = $monitorValue
            # A host.json from an older setup may carry fields that are no longer written; rewrite it then.
            Extra   = $script:LegacyUserProtection -or @($json.PSObject.Properties.Name | Where-Object { $_ -notin @('worker', 'tokenDpapiHex', 'monitor') }).Count -gt 0
        }
    }
    catch {
        Write-Warning "Existing host.json is unreadable and will be replaced: $($_.Exception.Message)"
        return $null
    }
}

# Returns 'machine' when only the elevated part can read the config (the old
# service config under ProgramData); otherwise writes/plans host.json itself.
function Assert-HostCredentials([string]$RegistrationToken) {
    # Keep this minimum aligned with the relay's TOKEN minimum.
    if ([string]::IsNullOrWhiteSpace($RegistrationToken) -or $RegistrationToken.Length -lt 32) {
        throw 'Host registration token (TOKEN / -Token) must contain at least 32 characters.'
    }
}

# The installer hands the registration token over in the process environment: never on a command line, in a
# file or a log. It is read once and removed from this process before anything else runs.
function Read-SetupTokenEnvironment {
    $name = 'BUBBLEPLAY_SETUP_TOKEN'
    $value = [Environment]::GetEnvironmentVariable($name, 'Process')
    if ([string]::IsNullOrEmpty($value)) { return $null }
    [Environment]::SetEnvironmentVariable($name, $null, 'Process')
    return $value
}

function Update-HostConfig {
    if ($ViewerOnly -and ($WorkerUrl -or $null -ne $Token)) { throw '-ViewerOnly cannot be combined with -WorkerUrl or -Token.' }
    $existing = Get-ExistingHostConfig
    $service = if (-not $existing -and (-not $WorkerUrl -or $null -eq $Token)) { Get-ServiceConfig } else { $null }
    $explicitToken = ConvertFrom-Secure $Token
    if ($null -eq $explicitToken) { $explicitToken = Read-SetupTokenEnvironment }
    $hasExplicitToken = $null -ne $explicitToken

    $source = $null; $worker = $null; $tok = $null
    if ($WorkerUrl -or $hasExplicitToken) {
        $source = 'parameters'
        $worker = if ($WorkerUrl) { ConvertTo-RelayWorkerUrl $WorkerUrl } elseif ($existing) { $existing.Worker } elseif ($service -and $service.Readable) { $service.Worker } else { $null }
        $tok = if ($hasExplicitToken) { $explicitToken } elseif ($existing) { $existing.Token } elseif ($service -and $service.Readable) { $service.Token } else { $null }
    }
    elseif ($existing) {
        $source = 'existing host.json'
        $worker = $existing.Worker; $tok = $existing.Token
    }
    elseif ($service -and $service.Readable) {
        $source = "service config $($service.Path)"
        $worker = $service.Worker; $tok = $service.Token
    }
    elseif ($service -and -not $service.Readable) {
        return 'machine'
    }
    elseif ($ViewerOnly) {
        Add-Step 'config' 'skipped' 'Viewer only: no relay is configured. Run the installer again, or setup-tray.ps1 -WorkerUrl <relay> -Token <token>, to add one.'
        return 'done'
    }
    else {
        throw 'No existing configuration found. Pass -WorkerUrl <relay address> and -Token (SecureString), or -ViewerOnly.'
    }
    if (-not $worker -or $worker -notmatch '^wss?://') { throw "Worker URL must be ws:// or wss:// (got '$worker')." }
    Assert-HostCredentials $tok
    $monitorValue = if ($PSBoundParameters.ContainsKey('Monitor') -or $Monitor) { $Monitor } elseif ($existing) { $existing.Monitor } else { $null }

    if ($existing -and $existing.Worker -eq $worker -and $existing.Token -eq $tok -and
        -not $existing.Extra -and $existing.Monitor -eq $monitorValue) {
        Add-Step 'config' 'unchanged' "$HostConfigPath already matches ($source)."
        return 'done'
    }
    if ($PSCmdlet.ShouldProcess($HostConfigPath, "Write host config from $source (secrets CurrentUser-DPAPI)")) {
        $config = [ordered]@{
            worker        = $worker
            tokenDpapiHex = Protect-UserHex $tok
            monitor       = if ($monitorValue) { $monitorValue } else { $null }
        }
        New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
        $temp = "$HostConfigPath.tmp"
        [IO.File]::WriteAllText($temp, ($config | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
        Move-Item -Force -LiteralPath $temp -Destination $HostConfigPath
        # Round-trip to prove the tray (same user) can decrypt it.
        $check = Get-ExistingHostConfig
        if (-not $check -or $check.Token -ne $tok) { throw 'host.json round-trip verification failed.' }
        if (-not $existing) { $script:configCreated = $true }
        Add-Step 'config' 'done' "Wrote $HostConfigPath from $source (worker $worker)."
    }
    else {
        Add-Step 'config' 'planned' "Write $HostConfigPath from $source (worker $worker)."
    }
    return 'done'
}

# --- Stop the running tray ---------------------------------------------------------
function Test-InstalledTrayPath([string]$Path) {
    if (-not $Path) { return $false }
    foreach ($root in @($MachineDir, $LegacyUserDir)) {
        if ([string]::Equals($Path, (Join-Path $root 'bubbleplay_tray.exe'), [StringComparison]::OrdinalIgnoreCase)) { return $true }
    }
    return $false
}

function Stop-RunningTray {
    $roots = @(($MachineDir.TrimEnd('\') + '\'), ($LegacyUserDir.TrimEnd('\') + '\'))
    $running = @(Get-Process bubbleplay_tray -ErrorAction SilentlyContinue |
        Where-Object { Test-InstalledTrayPath $_.Path })
    if ($running.Count -eq 0) { Add-Step 'stop-tray' 'skipped' 'Tray is not running.'; return }
    if (-not $PSCmdlet.ShouldProcess('bubbleplay_tray', 'Quit running tray (its host and admin agent exit with it)')) {
        Add-Step 'stop-tray' 'planned' "Quit $($running.Count) running tray process(es); the host and admin agent exit with the tray."
        return
    }
    $quit = $null
    $processIds = @($running | ForEach-Object { $_.Id })
    try {
        $quit = Start-Process -FilePath $running[0].Path -ArgumentList '--quit' -PassThru -WindowStyle Hidden
        $processIds += $quit.Id
        if (-not $quit.WaitForExit(10000)) { Add-Step 'stop-tray' 'warning' 'Tray quit request timed out after 10 seconds; stopping only matching installed tray processes.' }
        else {
            # The normal tray polls its quit event once per second. Allow a full
            # tick after the sender exits before falling back to forced stop.
            Start-Sleep -Milliseconds 1500
        }
    }
    catch { Add-Step 'stop-tray' 'warning' "Tray quit request failed; stopping only matching installed tray processes: $($_.Exception.Message)" }
    finally { if ($quit) { $quit.Dispose() } }
    foreach ($processId in @($processIds | Sort-Object -Unique)) {
        # Revalidate the current image before stopping a PID from the earlier
        # snapshot (or the quitter). Unrelated tray copies are never stopped.
        $current = Get-Process -Id $processId -ErrorAction SilentlyContinue
        if ($current -and (Test-InstalledTrayPath $current.Path)) { Stop-Process -Id $processId -Force -ErrorAction SilentlyContinue }
    }
    Get-Process bubbleplay-host, bubbleplay_app, bubbleplay_admin_agent -ErrorAction SilentlyContinue |
        Where-Object { $path = $_.Path; $path -and @($roots | Where-Object { $path.StartsWith($_, [StringComparison]::OrdinalIgnoreCase) }).Count } |
        Stop-Process -Force -ErrorAction SilentlyContinue
    Add-Step 'stop-tray' 'done' 'Tray and its host stopped.'
}

function Test-LegacyTrayRunning {
    $path = Join-Path $LegacyUserDir 'bubbleplay_tray.exe'
    return @(Get-Process bubbleplay_tray -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Test-SamePath $_.Path $path) }).Count -gt 0
}

function Remove-LegacyUserFiles([hashtable]$Sources) {
    if (-not (Test-Path -LiteralPath $LegacyUserDir)) { return }
    # A package without the app would leave the user with no app at all: keep the legacy folder (and its app) then.
    if ((Test-Path -LiteralPath (Join-Path $LegacyUserDir 'bubbleplay_app.exe')) -and -not $Sources.ContainsKey('bubbleplay_app.exe')) {
        Add-Step 'legacy-files' 'warning' "Kept ${LegacyUserDir}: it holds bubbleplay_app.exe and this package brings no app. Install a package that includes the app (or run update-tray.ps1 -AppOnly -AppDir <app folder>), then run setup again to remove the folder."
        return
    }
    if (-not $IsWhatIf) {
        Assert-ProtectedFiles
        foreach ($relative in $Sources.Keys) {
            if ((Get-Sha256 (Join-Path $MachineDir $relative)) -ne (Get-Sha256 $Sources[$relative])) { throw "Protected copy verification failed: $relative" }
        }
    }
    if ($PSCmdlet.ShouldProcess($LegacyUserDir, 'Delete legacy per-user program files after verifying protected replacement (data retained)')) { Remove-SafeTree $LegacyUserDir }
}

function Test-UserInstallExists {
    foreach ($path in @($TrayExe, (Join-Path $LegacyUserDir 'bubbleplay_tray.exe'), $HostConfigPath, $TraySettingsPath, $UninstallKey)) {
        if (Test-Path -LiteralPath $path) { return $true }
    }
    return $null -ne (Get-RunValue)
}

# Written by uninstall-tray.ps1 into kept user data: whether autostart was on when the uninstaller removed it.
# $null when there is no usable record.
function Read-AutostartRecord {
    $path = Join-Path $DataDir 'autostart-restore.json'
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { return $null }
    try { $record = Get-Content -LiteralPath $path -Raw | ConvertFrom-Json } catch { return $null }
    if ($null -eq $record -or -not ($record.PSObject.Properties.Name -contains 'autostart') -or $record.autostart -isnot [bool]) { return $null }
    return [bool]$record.autostart
}

function Set-UserAutostart([bool]$ExistingInstall) {
    # Updating the command of an enabled legacy install must not enable a user
    # who disabled autostart. Keep tray.json independent of the HKCU Run state.
    $command = "`"$TrayExe`""
    $current = Get-RunValue
    # An uninstall that kept the user's data left a record of the autostart state it removed: restore exactly that.
    # Without a record an update never enables autostart for someone who turned it off.
    $restoreOn = $false; $keepOff = $false
    $recorded = Read-AutostartRecord
    if ($null -ne $recorded -and $PSCmdlet.ShouldProcess((Join-Path $DataDir 'autostart-restore.json'), 'Apply and clear the autostart state recorded by the uninstaller')) {
        Remove-Item -LiteralPath (Join-Path $DataDir 'autostart-restore.json') -Force
        if ($recorded) { $restoreOn = $true } else { $keepOff = $true }
    }
    if ($keepOff) { Add-Step 'autostart' 'unchanged' 'Autostart was off when BubblePlay was uninstalled; it stays off.' }
    elseif ($ExistingInstall -and -not $restoreOn -and [string]::IsNullOrWhiteSpace($current)) {
        Add-Step 'autostart' 'unchanged' 'Existing install has autostart disabled; HKCU Run is unchanged.'
    }
    elseif ($current -eq $command) { Add-Step 'autostart' 'unchanged' "HKCU Run\$RunValue already set." }
    elseif ($PSCmdlet.ShouldProcess("$RunKey\$RunValue", "Set to $command")) {
        New-Item -Path $RunKey -Force -ErrorAction SilentlyContinue | Out-Null
        Set-ItemProperty -Path $RunKey -Name $RunValue -Value $command
        Add-Step 'autostart' 'done' "HKCU Run\$RunValue = $command"
    }
    else { Add-Step 'autostart' 'planned' "Set HKCU Run\$RunValue = $command" }

    if ($ExistingInstall) {
        Add-Step 'tray-settings' 'unchanged' 'Existing tray settings, including startAtLogin, are unchanged.'
        return
    }
    $settings = [ordered]@{ startAtLogin = $true }
    if ($PSCmdlet.ShouldProcess($TraySettingsPath, 'Write fresh-install startAtLogin=true')) {
        New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
        [IO.File]::WriteAllText($TraySettingsPath, ($settings | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
        Add-Step 'tray-settings' 'done' 'Fresh install: startAtLogin=true'
    }
    else { Add-Step 'tray-settings' 'planned' "Write $TraySettingsPath (fresh install, startAtLogin=true)." }
}

function Set-UserRegistration([bool]$ExistingInstall) {
    Set-UserAutostart $ExistingInstall

    # Start-menu shortcut
    if ($PSCmdlet.ShouldProcess($StartMenuShortcut, "Create shortcut to $TrayExe")) {
        New-Item -ItemType Directory -Force -Path (Split-Path $StartMenuShortcut) | Out-Null
        $shell = New-Object -ComObject WScript.Shell
        $link = $shell.CreateShortcut($StartMenuShortcut)
        $link.TargetPath = $TrayExe
        $link.WorkingDirectory = $InstallDir
        $link.Description = 'BubblePlay tray'
        $link.IconLocation = "$TrayExe,0"
        $link.Save()
        Add-Step 'start-menu' 'done' $StartMenuShortcut
    }
    else { Add-Step 'start-menu' 'planned' "Create $StartMenuShortcut -> $TrayExe" }

    # Send To entry (file transfer): bubbleplay_tray.exe --send-files <paths>
    if ($PSCmdlet.ShouldProcess($SendToShortcut, "Create Send To entry for $TrayExe --send-files")) {
        New-Item -ItemType Directory -Force -Path (Split-Path $SendToShortcut) | Out-Null
        $shell = New-Object -ComObject WScript.Shell
        $link = $shell.CreateShortcut($SendToShortcut)
        $link.TargetPath = $TrayExe
        $link.Arguments = '--send-files'
        $link.WorkingDirectory = $InstallDir
        $link.Description = 'Offer files to the connected BubblePlay viewer'
        $link.IconLocation = "$TrayExe,0"
        $link.Save()
        Add-Step 'send-to' 'done' $SendToShortcut
    }
    else { Add-Step 'send-to' 'planned' "Create $SendToShortcut -> $TrayExe --send-files" }

    # Apps & features entry (per user)
    $uninstallScript = Join-Path $InstallDir 'uninstall-tray.ps1'
    # The installer passes its own uninstaller; a script install keeps the PowerShell one.
    $entryCommand = if ($UninstallCommand) { "`"$UninstallCommand`"" } else { "`"$PowerShellExe`" -NoProfile -ExecutionPolicy Bypass -File `"$uninstallScript`"" }
    $displayVersion = $null
    try { $displayVersion = [string](Get-Content -LiteralPath (Join-Path $InstallDir 'release-manifest.json') -Raw | ConvertFrom-Json).version } catch { Write-Verbose 'No release version for the uninstall entry.' }
    if ($PSCmdlet.ShouldProcess($UninstallKey, 'Register per-user uninstall entry')) {
        New-Item -Path $UninstallKey -Force | Out-Null
        $sizeKb = 0
        try { $sizeKb = [int](((Get-ChildItem -LiteralPath $InstallDir -Recurse -File | Measure-Object Length -Sum).Sum) / 1KB) } catch { }
        $values = [ordered]@{
            DisplayName     = 'BubblePlay'
            Publisher       = 'BubblePlay'
            DisplayIcon     = "$TrayExe,0"
            InstallLocation = $InstallDir
            UninstallString = $entryCommand
            InstallDate     = [DateTime]::Now.ToString('yyyyMMdd')
        }
        if ($displayVersion) { $values.DisplayVersion = $displayVersion }
        foreach ($entry in $values.GetEnumerator()) { Set-ItemProperty -Path $UninstallKey -Name $entry.Key -Value $entry.Value }
        foreach ($name in 'NoModify', 'NoRepair') { New-ItemProperty -Path $UninstallKey -Name $name -PropertyType DWord -Value 1 -Force | Out-Null }
        New-ItemProperty -Path $UninstallKey -Name EstimatedSize -PropertyType DWord -Value $sizeKb -Force | Out-Null
        Add-Step 'uninstall-entry' 'done' "$UninstallKey -> $entryCommand"
    }
    else { Add-Step 'uninstall-entry' 'planned' "Register $UninstallKey (UninstallString: $entryCommand)" }
}

function Start-Tray {
    if ($NoLaunch) { Add-Step 'launch' 'skipped' '-NoLaunch given.'; return }
    if ($IsElevated) { throw 'Only the unelevated parent may launch the tray.' }
    if (@(Get-Process bubbleplay_tray -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Test-SamePath $_.Path $TrayExe) }).Count) { Add-Step 'launch' 'unchanged' 'The installed tray is running.'; return }
    if (-not $PSCmdlet.ShouldProcess($TrayExe, 'Start tray')) { Add-Step 'launch' 'planned' "Start $TrayExe."; return }
    Start-Process -FilePath $TrayExe -WorkingDirectory $InstallDir
    $deadline = [DateTime]::UtcNow.AddSeconds(15)
    do {
        Start-Sleep -Milliseconds 500
        $tray = Get-Process bubbleplay_tray -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -and (Test-SamePath $_.Path $TrayExe) } | Select-Object -First 1
    } until ($tray -or [DateTime]::UtcNow -gt $deadline)
    if (-not $tray) { throw 'The installed tray did not start. Start BubblePlay from the Start menu or sign out and back in.' }
    Add-Step 'launch' 'done' "Tray running (pid $($tray.Id))."
}

function Write-Receipt {
    if ($IsElevated -or $MachinePhase) { throw 'Machine setup never writes user receipts.' }
    $receipt.finishedUtc = [DateTimeOffset]::UtcNow.ToString('o')
    $json = $receipt | ConvertTo-Json -Depth 6
    if ($IsWhatIf) {
        Write-Host '--- plan receipt (not written under -WhatIf) ---'
        Write-Output $json
        return
    }
    try {
        $dir = Join-Path $DataDir 'receipts'
        # Includes DataDir itself and every ancestor. Check before creation so
        # even an absent receipts folder below a junction cannot redirect writes.
        Assert-NoReparse $dir
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        Assert-NoReparse $dir
        $path = Join-Path $dir ("setup-tray-{0}-{1}.json" -f [DateTime]::UtcNow.ToString('yyyyMMddTHHmmssfffZ'), [Guid]::NewGuid().ToString('N'))
        Assert-NoReparse $path
        # Never replace an existing file, including a planted link or hard link.
        $stream = [IO.File]::Open($path, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
        try {
            $bytes = [Text.UTF8Encoding]::new($false).GetBytes($json)
            $stream.Write($bytes, 0, $bytes.Length)
        }
        finally { $stream.Dispose() }
        Write-Host "Receipt: $path"
    }
    catch { Write-Warning "Skipping setup receipt: $($_.Exception.Message)" -WarningAction Continue }
}

# After a failed setup: start whichever installed tray exists (machine copy first), if none runs in this desktop
# session. After a rollback the elevated phase has already started it.
function Restore-Tray {
    $session = (Get-Process -Id $PID).SessionId
    if (Get-Process bubbleplay_tray -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $session }) { return }
    foreach ($candidate in @($TrayExe, (Join-Path $LegacyUserDir 'bubbleplay_tray.exe'))) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            try { Start-Process -FilePath $candidate -WorkingDirectory (Split-Path -Parent $candidate); Write-Warning "Setup failed; restarted the tray from $candidate." } catch { }
            return
        }
    }
}
