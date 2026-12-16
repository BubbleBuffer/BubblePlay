#Requires -Version 7.0
<#
.SYNOPSIS
    Real install, failed upgrade, upgrade, uninstall and script-install-upgrade scenarios for the one-file installer.
.DESCRIPTION
    Every installer run asks for Admin mode (/ADMINMODE): the per-user default is covered by test-peruser-ci.ps1.
    DISPOSABLE GITHUB-HOSTED RUNNER ONLY. It installs and uninstalls BubblePlay for real (Program Files, scheduled
    tasks, registry), so it refuses to run anywhere else. The runner account is always an elevated administrator,
    so the parent setup phase is told to accept that (BUBBLEPLAY_SETUP_CI_ELEVATED_PARENT); the elevated machine
    phase and every package, ACL and task check run unchanged.
    The registration token is a random value made here; each scenario asserts it never reaches a log, a receipt,
    a temp file or the installed files.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$InstallerV1,
    [Parameter(Mandatory)][string]$InstallerV2,
    [Parameter(Mandatory)][string]$PackageV1,
    [Parameter(Mandatory)][string]$VersionV1,
    [Parameter(Mandatory)][string]$VersionV2
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This test installs and removes BubblePlay for real. It runs only on a GitHub-hosted runner, never on a developer PC.'
}
$env:BUBBLEPLAY_SETUP_CI_ELEVATED_PARENT = '1'
$bp = Join-Path $env:ProgramFiles 'BubblePlay'
$data = Join-Path $env:LOCALAPPDATA 'BubblePlay'
$setupDir = Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay Setup'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BubblePlay'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$relay = 'relay.ci.invalid'
$logDir = Join-Path $env:RUNNER_TEMP 'installer-test-logs'
New-Item -ItemType Directory -Force -Path $logDir | Out-Null
$rng = [Security.Cryptography.RandomNumberGenerator]::Create()
$tokenBytes = New-Object byte[] 30; $rng.GetBytes($tokenBytes)
$token = 'CI' + [Convert]::ToBase64String($tokenBytes).Replace('+', 'a').Replace('/', 'b').Replace('=', 'c')
$scenario = ''
function Assert([bool]$Condition, [string]$Message) { if (-not $Condition) { throw "[$scenario] $Message" } }
function Step([string]$Name) { $script:scenario = $Name; Write-Host "::group::$Name" }
function Done { Write-Host '::endgroup::' }
. (Join-Path $PSScriptRoot 'stage-probe.ps1')

function Invoke-Installer([string]$Path, [string[]]$Arguments, [string]$Token) {
    $log = Join-Path $logDir ("{0}-{1}.log" -f $script:scenario.Split(' ')[0], (Get-Date -Format 'HHmmss'))
    if ($Token) { $env:BUBBLEPLAY_SETUP_TOKEN = $Token }
    try {
        $p = Start-Process -FilePath $Path -ArgumentList (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/NOLAUNCH', "/LOG=$log") + $(if ($Arguments -contains '/NOADMINMODE') { @() } else { @('/ADMINMODE') }) + $Arguments) -Wait -PassThru
    }
    finally { Remove-Item Env:\BUBBLEPLAY_SETUP_TOKEN -ErrorAction SilentlyContinue }
    Write-Host "installer exit code $($p.ExitCode)"
    return $p.ExitCode
}
function Get-TreeHashes([string]$Root) {
    $map = [ordered]@{}
    if (Test-Path -LiteralPath $Root) {
        Get-ChildItem -LiteralPath $Root -Recurse -File -Force | Sort-Object FullName | ForEach-Object {
            $map[$_.FullName.Substring($Root.Length)] = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash
        }
    }
    return $map
}
function Test-SameTree($A, $B) { (($A.Keys -join '|') -eq ($B.Keys -join '|')) -and (($A.Values -join '|') -eq ($B.Values -join '|')) }
function Test-TaskExists([string]$Name) {
    & schtasks.exe /query /tn "\BubblePlay\$Name" *> $null
    return $LASTEXITCODE -eq 0
}
function Get-InstalledVersion {
    $path = Join-Path $bp 'release-manifest.json'
    if (-not (Test-Path -LiteralPath $path)) { return $null }
    return [string](Get-Content -LiteralPath $path -Raw | ConvertFrom-Json).version
}
function Test-FileHasText([string]$Path, [string]$Text) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    foreach ($encoding in @([Text.Encoding]::ASCII, [Text.Encoding]::Unicode, [Text.Encoding]::UTF8)) {
        if ($encoding.GetString($bytes).Contains($Text)) { return $true }
    }
    return $false
}
function Assert-TokenNowhere {
    $roots = @($logDir, $data, $bp, $env:TEMP, $setupDir, (Join-Path $env:ProgramData 'BubblePlay')) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }
    foreach ($root in $roots) {
        foreach ($file in Get-ChildItem -LiteralPath $root -Recurse -File -Force -ErrorAction SilentlyContinue) {
            if ($file.Length -gt 200MB) { continue }
            $hit = $false
            try { $hit = Test-FileHasText $file.FullName $token } catch { continue }
            Assert (-not $hit) "The registration token appears in $($file.FullName)."
        }
    }
}
function Assert-Installed([string]$Version, [string]$UninstallMode, [bool]$ExpectAutostart = $true) {
    Assert ((Get-InstalledVersion) -eq $Version) "Installed version is not $Version."
    foreach ($file in 'bubbleplay_tray.exe', 'bubbleplay-host.exe', 'bubbleplay_admin_agent.exe', 'setup-tray.ps1', 'uninstall-tray.ps1') {
        Assert (Test-Path -LiteralPath (Join-Path $bp $file)) "Missing $file in Program Files."
    }
    Assert (-not (Test-Path -LiteralPath (Join-Path $bp 'install-incomplete.json'))) 'The install-incomplete marker is present.'
    foreach ($task in 'AdminAgent', 'TrayAtLogon') { Assert (Test-TaskExists $task) "Scheduled task $task is missing." }
    $writers = @((Get-Acl -LiteralPath $bp).Access | Where-Object {
        $_.AccessControlType -eq 'Allow' -and $_.IdentityReference.Value -match '(^|\\)(Users|Everyone|Authenticated Users)$' -and
        ($_.FileSystemRights -band ([Security.AccessControl.FileSystemRights]::WriteData -bor [Security.AccessControl.FileSystemRights]::AppendData -bor [Security.AccessControl.FileSystemRights]::Delete -bor [Security.AccessControl.FileSystemRights]::ChangePermissions))
    })
    Assert ($writers.Count -eq 0) ("Program Files\BubblePlay is writable by ordinary users: $((@($writers | ForEach-Object { "$($_.IdentityReference) $($_.FileSystemRights) inherit=$($_.IsInherited) flags=$($_.InheritanceFlags)" })) -join '; ')")
    # Setup never turns autostart on for a user who turned it off.
    if ($ExpectAutostart) { Assert ($null -ne (Get-ItemProperty -Path $runKey -Name BubblePlayTray -ErrorAction SilentlyContinue)) 'HKCU Run autostart is missing.' }
    $entry = Get-ItemProperty -Path $uninstallKey -ErrorAction SilentlyContinue
    Assert ($null -ne $entry) 'The Apps & Features entry is missing.'
    Assert ($entry.DisplayVersion -eq $Version) "Apps & Features shows $($entry.DisplayVersion), not $Version."
    $count = @(Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall' | Where-Object { (Get-ItemProperty $_.PSPath).PSObject.Properties['DisplayName'] -and (Get-ItemProperty $_.PSPath).DisplayName -eq 'BubblePlay' }).Count
    Assert ($count -eq 1) "Expected one BubblePlay entry in Apps & Features, found $count."
    if ($UninstallMode -eq 'installer') {
        Assert ($entry.UninstallString -like '*unins000.exe*') 'The uninstall entry does not use the installer uninstaller.'
        Assert (Test-Path -LiteralPath (Join-Path $setupDir 'unins000.exe')) 'The uninstaller is missing.'
    }
    else { Assert ($entry.UninstallString -like '*uninstall-tray.ps1*') 'A script install must keep the script uninstaller.' }
}
function Assert-Removed {
    Assert (-not (Test-Path -LiteralPath $bp)) 'Program Files\BubblePlay is still there.'
    foreach ($task in 'AdminAgent', 'SecureDesktop', 'AdminModeOff', 'TrayAtLogon') { Assert (-not (Test-TaskExists $task)) "Scheduled task $task is still registered." }
    Assert ($null -eq (Get-ItemProperty -Path $runKey -Name BubblePlayTray -ErrorAction SilentlyContinue)) 'The autostart entry is still there.'
    Assert (-not (Test-Path -LiteralPath $uninstallKey)) 'The Apps & Features entry is still there.'
    Assert (-not (Test-Path -LiteralPath (Join-Path $setupDir 'unins000.exe'))) 'The uninstaller is still there.'
}
function Show-Diagnostics {
    Write-Host '--- diagnostics ---'
    Get-ChildItem -LiteralPath $logDir -File -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "== $($_.Name)"; Get-Content $_.FullName -Tail 40 }
    $receipts = Join-Path $data 'receipts'
    if (Test-Path $receipts) { Get-ChildItem $receipts -File | Select-Object -Last 2 | ForEach-Object { Write-Host "== $($_.Name)"; Get-Content $_.FullName -Raw | ForEach-Object { $_ -replace [regex]::Escape($token), '<token>' } } }
}

# Some developer tools give their sandbox accounts write access on the user's temp folder. Setup refuses a package whose
# folders, or the folders above them, other accounts can replace, so the installer unpacks into a private folder instead
# of below %TEMP%. Both grants are run: Modify with delete-child (the rights the check names for a folder above the
# package) and Modify alone (what a file inherits); the unpacked payload must carry no entry besides the user, SYSTEM and
# Administrators, in either case.
function Test-WritableTemp([string]$Name, [string]$Grant, [bool]$DeleteChild) {
    Step $Name
    $other = 'bpci-other'
    $pw = 'Aa1!' + $token.Substring(2, 10)  # 14 characters: longer ones make net.exe ask a question
    $netOut = (& net.exe user $other $pw /add 2>&1 | Out-String).Trim()
    Assert ($LASTEXITCODE -eq 0) "The second local account could not be created: $netOut"
    $tempGranted = $false
    try {
        & icacls.exe $env:TEMP /grant "${other}:$Grant" *> $null
        Assert ($LASTEXITCODE -eq 0) 'The grant on %TEMP% failed.'
        $tempGranted = $true
        $r = [Security.AccessControl.FileSystemRights]
        $entry = @((Get-Acl -LiteralPath $env:TEMP).Access | Where-Object { $_.IdentityReference.Value -like "*\$other" -and (($_.FileSystemRights -band $r::Modify) -eq $r::Modify) -and ((($_.FileSystemRights -band $r::DeleteSubdirectoriesAndFiles) -ne 0) -eq $DeleteChild) -and $_.InheritanceFlags -eq 'ContainerInherit, ObjectInherit' })
        Assert ($entry.Count -eq 1) 'The second account does not have the intended inheritable entry on %TEMP%.'
        $allowed = @('S-1-5-18', 'S-1-5-32-544', [Security.Principal.WindowsIdentity]::GetCurrent().User.Value)
        $roots = @((Join-Path $data '*.stage'), (Join-Path $env:TEMP 'is-*.tmp\payload'))
        function Assert-NoStageLeft { Assert (@(Get-ChildItem -LiteralPath $data -Filter '*.stage' -Force -ErrorAction SilentlyContinue).Count -eq 0) 'The installer left its unpacked folder behind.' }
        # Admin mode: first install, then an update.
        $probe = Start-StageProbe $roots $allowed
        $code = Invoke-Installer $InstallerV1 @("/RELAY=https://$relay") $token
        Receive-StageProbe $probe 'Admin mode install'
        Assert ($code -eq 0) 'Admin mode install failed with a writable %TEMP%.'
        Assert-Installed $VersionV1 'installer'; Assert-NoStageLeft
        Assert ((Invoke-Installer $InstallerV2 @() '') -eq 0) 'Admin mode update failed with a writable %TEMP%.'
        Assert-Installed $VersionV2 'installer'; Assert-NoStageLeft
        Assert ((Start-Process -FilePath (Join-Path $setupDir 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/REMOVEDATA' -Wait -PassThru).ExitCode -eq 0) 'Uninstall failed.'
        Assert-Removed
        # Per-user mode: first install, then an update.
        $userManifest = Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay\release-manifest.json'
        $probe = Start-StageProbe $roots $allowed
        $code = Invoke-Installer $InstallerV1 @('/NOADMINMODE', "/RELAY=https://$relay") $token
        Receive-StageProbe $probe 'Per-user install'
        Assert ($code -eq 0) 'Per-user install failed with a writable %TEMP%.'
        Assert (([string](Get-Content -LiteralPath $userManifest -Raw | ConvertFrom-Json).version) -eq $VersionV1) 'Per-user install is not V1.'; Assert-NoStageLeft
        Assert ((Invoke-Installer $InstallerV2 @('/NOADMINMODE') '') -eq 0) 'Per-user update failed with a writable %TEMP%.'
        Assert (([string](Get-Content -LiteralPath $userManifest -Raw | ConvertFrom-Json).version) -eq $VersionV2) 'Per-user update is not V2.'; Assert-NoStageLeft
        Assert-TokenNowhere
        Assert ((Start-Process -FilePath (Join-Path $setupDir 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/REMOVEDATA' -Wait -PassThru).ExitCode -eq 0) 'Per-user uninstall failed.'
        Assert (-not (Test-Path -LiteralPath (Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay'))) 'The per-user install was not removed.'
        if ($DeleteChild) {
            # The check itself stays as strict: a package folder another account can change is still refused.
            $bad = Join-Path $env:USERPROFILE 'Downloads\writable-package'
            Expand-Archive -LiteralPath $PackageV1 -DestinationPath $bad -Force
            & icacls.exe $bad /grant "${other}:(OI)(CI)M" *> $null
            Assert ($LASTEXITCODE -eq 0) 'The grant on the package folder failed.'
            $out = & "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File (Join-Path $bad 'setup-tray.ps1') -SourceDir $bad -NoLaunch -ViewerOnly 2>&1 | Out-String
            Assert ($LASTEXITCODE -ne 0) 'Setup accepted a package folder another account can change.'
            Assert ($out -like '*can be changed by other users*') 'The refusal did not name the writable package folder.'
            Assert (-not (Test-Path -LiteralPath $bp)) 'A refused package folder still installed something.'
        }
    }
    finally {
        if ($tempGranted) { & icacls.exe $env:TEMP /remove:g $other *> $null }
        & net.exe user $other /delete *> $null
    }
    Done
}

try {
    Step 'S0 bad relay is refused before anything is written'
    foreach ($bad in 'http://relay.example', 'ftp://relay.example', 'https://relay.example/other') {
        $code = Invoke-Installer $InstallerV1 @("/RELAY=$bad") $token
        Assert ($code -ne 0) "A bad relay address ($bad) must fail the install."
        Assert (-not (Test-Path -LiteralPath $bp) -and -not (Test-Path -LiteralPath (Join-Path $setupDir 'unins000.exe'))) 'A refused install left files behind.'
    }
    Done

    Step 'S1 fresh install with relay and token'
    Assert ((Invoke-Installer $InstallerV1 @("/RELAY=https://$relay") $token) -eq 0) 'Fresh install failed.'
    Assert-Installed $VersionV1 'installer'
    $config = Get-Content -LiteralPath (Join-Path $data 'host.json') -Raw | ConvertFrom-Json
    Assert ($config.worker -eq "wss://$relay/host-ws") "The relay was stored as '$($config.worker)'."
    Assert ($config.tokenDpapiHex -and $config.tokenDpapiHex -ne $token) 'The token is not stored DPAPI-wrapped.'
    Assert-TokenNowhere
    Done

    Step 'S2 failed upgrade keeps the previous version working'
    [IO.File]::WriteAllText((Join-Path $data 'device-key.bin'), 'synthetic key material')
    [IO.File]::WriteAllText((Join-Path $data 'pairings.json'), '{"synthetic":true}')
    $before = Get-TreeHashes $bp
    $configHash = (Get-FileHash (Join-Path $data 'host.json')).Hash
    $held = [IO.File]::Open((Join-Path $bp 'QUICKSTART.md'), 'Open', 'Read', 'None')
    try { $code = Invoke-Installer $InstallerV2 @() '' } finally { $held.Dispose() }
    Assert ($code -ne 0) 'An upgrade that cannot replace a file must fail.'
    Assert (Test-SameTree $before (Get-TreeHashes $bp)) 'A failed upgrade changed the installed files.'
    Assert-Installed $VersionV1 'installer'
    Assert ((Get-FileHash (Join-Path $data 'host.json')).Hash -eq $configHash) 'A failed upgrade changed the relay configuration.'
    Done

    Step 'S2b a staged file changed between the copy and the administrator prompt is refused'
    # The hook only exists on this runner (Test-CiElevatedParent): it changes one staged file after the copy was
    # hashed. A swapped script writes a marker file as its first action, so "refused" and "ran elevated and then
    # failed" differ: the marker must not exist. A changed program has no such marker; the refusal and the
    # unchanged tree are the evidence there.
    $marker = Join-Path $env:ProgramData 'BubblePlay-ci-tamper-marker.txt'
    foreach ($tampered in 'setup-tray.ps1', 'setup-user.ps1', 'bubbleplay-host.exe') {
        Remove-Item -LiteralPath $marker -Force -ErrorAction SilentlyContinue
        $env:BUBBLEPLAY_SETUP_CI_TAMPER = $tampered
        try { $code = Invoke-Installer $InstallerV2 @() '' } finally { Remove-Item Env:\BUBBLEPLAY_SETUP_CI_TAMPER -ErrorAction SilentlyContinue }
        Assert (-not (Test-Path -LiteralPath $marker)) "The swapped $tampered ran with administrator rights."
        Assert ($code -ne 0) "An upgrade whose staged $tampered changed after the copy must fail."
        Assert (Test-SameTree $before (Get-TreeHashes $bp)) "A changed staged $tampered still changed the installed files."
        Assert-Installed $VersionV1 'installer'
        Assert (-not (Test-Path -LiteralPath (Join-Path $bp 'install-incomplete.json'))) 'A refused staged package left the incomplete marker.'
    }
    Done

    Step 'S2c an active session stops the upgrade after the prompt, before anything is stopped or changed'
    $session = New-Object Threading.Mutex($false, 'Local\BubblePlay.App.ViewerSession')
    try { $code = Invoke-Installer $InstallerV2 @() '' } finally { $session.Dispose() }
    Assert ($code -ne 0) 'An upgrade during an active session must stop.'
    Assert (Test-SameTree $before (Get-TreeHashes $bp)) 'An upgrade during a session changed the installed files.'
    Assert-Installed $VersionV1 'installer'
    Done

    Step 'S3 upgrade keeps configuration, keys and pairings'
    Assert ((Invoke-Installer $InstallerV2 @() '') -eq 0) 'Upgrade failed.'
    Assert-Installed $VersionV2 'installer'
    Assert ((Get-FileHash (Join-Path $data 'host.json')).Hash -eq $configHash) 'The upgrade rewrote host.json.'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'device-key.bin')) -eq 'synthetic key material') 'The device key changed.'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'pairings.json')) -eq '{"synthetic":true}') 'Pairings changed.'
    Assert-TokenNowhere
    Done

    Step 'S4a uninstall keeps user data by default'
    Assert ((Start-Process -FilePath (Join-Path $setupDir 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru).ExitCode -eq 0) 'Uninstall failed.'
    Assert-Removed
    Assert (Test-Path -LiteralPath (Join-Path $data 'host.json')) 'Uninstall removed the relay configuration without being asked.'
    Assert (Test-Path -LiteralPath (Join-Path $data 'device-key.bin')) 'Uninstall removed the device key without being asked.'
    Done

    Step 'S4b reinstall over kept data, then uninstall with /REMOVEDATA'
    Assert ((Invoke-Installer $InstallerV1 @() '') -eq 0) 'Reinstall over kept configuration failed.'
    Assert-Installed $VersionV1 'installer'
    Assert ((Get-FileHash (Join-Path $data 'host.json')).Hash -eq $configHash) 'Reinstall changed the kept configuration.'
    Assert (-not (Test-Path -LiteralPath (Join-Path $data 'autostart-restore.json'))) 'The autostart record was not cleared by the reinstall.'
    # Autostart was on before the uninstall, so it is on again (Assert-Installed checked HKCU Run). Now the other case:
    # autostart off before the uninstall must stay off after the next install.
    Remove-ItemProperty -Path $runKey -Name BubblePlayTray
    Assert ((Start-Process -FilePath (Join-Path $setupDir 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru).ExitCode -eq 0) 'Second uninstall failed.'
    Assert-Removed
    Assert (Test-Path -LiteralPath (Join-Path $data 'autostart-restore.json')) 'The uninstaller did not record the autostart state in the kept data.'
    Assert ((Invoke-Installer $InstallerV1 @() '') -eq 0) 'Second reinstall over kept data failed.'
    Assert-Installed $VersionV1 'installer' $false
    Assert ($null -eq (Get-ItemProperty -Path $runKey -Name BubblePlayTray -ErrorAction SilentlyContinue)) 'Autostart came back although it was off before the uninstall.'
    Assert (-not (Test-Path -LiteralPath (Join-Path $data 'autostart-restore.json'))) 'The autostart record was not cleared by the second reinstall.'
    Assert ((Start-Process -FilePath (Join-Path $setupDir 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/REMOVEDATA' -Wait -PassThru).ExitCode -eq 0) 'Uninstall with data removal failed.'
    Assert-Removed
    Assert (-not (Test-Path -LiteralPath $data)) 'The user data folder was not removed.'
    Done

    Step 'S5 upgrade over a script-based install'
    $dir = Join-Path $env:USERPROFILE 'Downloads\script-install'  # setup refuses a package folder other users can change, and RUNNER_TEMP is one
    Expand-Archive -LiteralPath $PackageV1 -DestinationPath $dir -Force
    $helper = Join-Path $env:RUNNER_TEMP 'script-install.ps1'
    @'
$secure = ConvertTo-SecureString -String $env:BUBBLEPLAY_SETUP_TOKEN -AsPlainText -Force
Remove-Item Env:\BUBBLEPLAY_SETUP_TOKEN
& (Join-Path $env:SCRIPT_INSTALL_DIR 'setup-tray.ps1') -SourceDir $env:SCRIPT_INSTALL_DIR -WorkerUrl ('wss://' + $env:SCRIPT_RELAY + '/host-ws') -Token $secure -NoLaunch
'@ | Set-Content -LiteralPath $helper -Encoding UTF8
    $env:SCRIPT_INSTALL_DIR = $dir; $env:SCRIPT_RELAY = $relay; $env:BUBBLEPLAY_SETUP_TOKEN = $token
    try { & "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File $helper } finally { Remove-Item Env:\BUBBLEPLAY_SETUP_TOKEN -ErrorAction SilentlyContinue }
    Assert ($LASTEXITCODE -eq 0) 'The script-based install failed.'
    Assert-Installed $VersionV1 'script'
    $scriptConfigHash = (Get-FileHash (Join-Path $data 'host.json')).Hash
    Assert ((Invoke-Installer $InstallerV2 @() '') -eq 0) 'The installer could not upgrade a script-based install.'
    Assert-Installed $VersionV2 'installer'
    Assert ((Get-FileHash (Join-Path $data 'host.json')).Hash -eq $scriptConfigHash) 'The upgrade changed the script install configuration.'
    Assert-TokenNowhere
    Assert ((Start-Process -FilePath (Join-Path $setupDir 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/REMOVEDATA' -Wait -PassThru).ExitCode -eq 0) 'Final uninstall failed.'
    Assert-Removed
    Done

    Test-WritableTemp 'S6 another local account may change %TEMP% (inheritable Modify and delete-child): install and update still work, in both modes' '(OI)(CI)(M,DC)' $true
    Test-WritableTemp 'S6b the same with inheritable Modify only, no delete-child' '(OI)(CI)M' $false
    Write-Host 'All installer scenarios passed.'
}
catch {
    Show-Diagnostics
    throw
}

exit 0
