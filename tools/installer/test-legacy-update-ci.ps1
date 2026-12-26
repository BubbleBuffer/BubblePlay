#Requires -Version 7.0
<#
.SYNOPSIS
    An update of an earlier release's protected install (Admin mode) by the installer built in this run.
.DESCRIPTION
    Not part of the permanent suite: the Package workflow runs it only when started by hand with the run id of the
    earlier Package run (input legacy_installer_run). A hosted runner has no unelevated session and the shipped installer
    refuses an elevated start, so the old side is that release's own sources built with its own installer script from the
    CI package of that run (CI hooks, a ci version). The new installer is this run's CI copy, so the update runs the
    code of this commit. DISPOSABLE GITHUB-HOSTED RUNNER ONLY: it installs and removes BubblePlay for real.

    The old tray runs during both updates. In the first one the new version's registration fails, so the old version
    must come back complete and running; the second one must be kept. The runner has no relay, and an old version may not
    be able to say whether it was online, so setup keeps the new one with a note in its log.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$InstallerOld,
    [Parameter(Mandatory)][string]$VersionOld,
    [Parameter(Mandatory)][string]$InstallerNew,
    [Parameter(Mandatory)][string]$VersionNew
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
$relay = 'relay.ci.invalid'
$logDir = Join-Path $env:RUNNER_TEMP 'installer-legacy-logs'
New-Item -ItemType Directory -Force -Path $logDir | Out-Null
$rng = [Security.Cryptography.RandomNumberGenerator]::Create()
$tokenBytes = New-Object byte[] 30; $rng.GetBytes($tokenBytes)
$token = 'CI' + [Convert]::ToBase64String($tokenBytes).Replace('+', 'a').Replace('/', 'b').Replace('=', 'c')
$scenario = ''
function Assert([bool]$Condition, [string]$Message) { if (-not $Condition) { throw "[$scenario] $Message" } }
function Step([string]$Name) { $script:scenario = $Name; Write-Host "::group::$Name" }
function Done { Write-Host '::endgroup::' }
function Get-InstalledTray { @(Get-Process bubbleplay_tray -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith("$bp\", [StringComparison]::OrdinalIgnoreCase) }) }
function Get-ProgramFiles { @(Get-ChildItem -LiteralPath $bp -Recurse -File -Force | Get-FileHash | ForEach-Object { "$($_.Path) $($_.Hash)" } | Sort-Object) -join "`n" }
# Exactly one tray, the installed one, and still so a few seconds later.
function Assert-TrayRuns([string]$Message) {
    for ($i = 0; $i -lt 60 -and @(Get-InstalledTray).Count -ne 1; $i++) { Start-Sleep -Milliseconds 500 }
    Start-Sleep -Seconds 3
    Assert (@(Get-InstalledTray).Count -eq 1 -and @(Get-Process bubbleplay_tray).Count -eq 1) $Message
}
function Invoke-Installer([string]$Path, [string[]]$Arguments, [string]$Token) {
    $log = Join-Path $logDir ("{0}-{1}.log" -f $script:scenario.Split(' ')[0], (Get-Date -Format 'HHmmss'))
    if ($Token) { $env:BUBBLEPLAY_SETUP_TOKEN = $Token }
    try { $p = Start-Process -FilePath $Path -ArgumentList (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$log") + $Arguments) -PassThru }
    finally { Remove-Item Env:\BUBBLEPLAY_SETUP_TOKEN -ErrorAction SilentlyContinue }
    # Not -Wait: that would also wait for the tray the installer starts.
    if (-not $p.WaitForExit(600000)) { throw "[$scenario] The installer did not end within 10 minutes." }
    $script:installerLog = $log
    Write-Host "installer exit code $($p.ExitCode)"
    return $p.ExitCode
}
function Test-TaskExists([string]$Name) { & schtasks.exe /query /tn "\BubblePlay\$Name" *> $null; return $LASTEXITCODE -eq 0 }
function Get-InstalledVersion {
    $path = Join-Path $bp 'release-manifest.json'
    if (-not (Test-Path -LiteralPath $path)) { return $null }
    return [string](Get-Content -LiteralPath $path -Raw | ConvertFrom-Json).version
}
function Assert-ProtectedInstall([string]$Version) {
    Assert ((Get-InstalledVersion) -eq $Version) "Installed version is not $Version (it is '$(Get-InstalledVersion)')."
    foreach ($file in 'bubbleplay_tray.exe', 'bubbleplay-host.exe', 'bubbleplay_admin_agent.exe') { Assert (Test-Path -LiteralPath (Join-Path $bp $file)) "Missing $file in Program Files." }
    Assert (-not (Test-Path -LiteralPath (Join-Path $bp 'install-incomplete.json'))) 'The install-incomplete marker is present.'
    foreach ($task in 'AdminAgent', 'TrayAtLogon') { Assert (Test-TaskExists $task) "Scheduled task $task is missing." }
    $ordinary = @((Get-Acl -LiteralPath $bp).Access | Where-Object { $_.AccessControlType -eq 'Allow' -and $_.IdentityReference.Value -match '(^|\\)(Users|Everyone|Authenticated Users)$' -and ($_.FileSystemRights -band ([Security.AccessControl.FileSystemRights]::WriteData -bor [Security.AccessControl.FileSystemRights]::Delete -bor [Security.AccessControl.FileSystemRights]::ChangePermissions)) })
    Assert ($ordinary.Count -eq 0) 'Program Files\BubblePlay is writable by ordinary users.'
    $entry = Get-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BubblePlay' -ErrorAction SilentlyContinue
    Assert ($null -ne $entry -and $entry.DisplayVersion -eq $Version) "Apps & Features does not show $Version."
}

try {
    Step 'L1 the old release installer makes the protected install'
    Assert ((Invoke-Installer $InstallerOld @('/ADMINMODE', '/NOLAUNCH', "/RELAY=https://$relay") $token) -eq 0) 'The old installer failed on a clean machine.'
    Assert-ProtectedInstall $VersionOld
    [IO.File]::WriteAllText((Join-Path $data 'device-key.bin'), 'synthetic key material')
    [IO.File]::WriteAllText((Join-Path $data 'pairings.json'), '{"synthetic":true}')
    $configHash = (Get-FileHash (Join-Path $data 'host.json')).Hash
    & schtasks.exe /run /tn '\BubblePlay\TrayAtLogon' | Out-Host
    Assert-TrayRuns 'The old tray does not run.'
    $oldFiles = Get-ProgramFiles
    Done

    Step 'L2 an update that cannot be registered brings the old version back and starts it'
    $failRegistration = Join-Path $env:ProgramData 'BUBBLEPLAY_SETUP_CI_REGISTRATION.txt'  # read by the new CI installer
    Set-Content -LiteralPath $failRegistration -Value $VersionNew
    try { $code = Invoke-Installer $InstallerNew @() '' } finally { Remove-Item -LiteralPath $failRegistration -Force }
    Assert ($code -ne 0) 'An update that was taken back reported success.'
    Assert ([bool](Select-String -LiteralPath $installerLog -SimpleMatch 'The new version could not be set up (CI: the registration fails). The previous version is back.' -Quiet)) 'The installer does not say that the previous version is back, with nothing left to do.'
    Assert ((Get-ProgramFiles) -eq $oldFiles) 'The program files are not the old ones.'
    Assert-ProtectedInstall $VersionOld
    Assert-TrayRuns 'Not exactly one tray, the old one, runs after the rollback.'
    Done

    Step 'L3 this commit installer updates it in Admin mode and keeps configuration, keys and pairings'
    Assert ((Invoke-Installer $InstallerNew @() '') -eq 0) 'The update failed.'
    Assert-ProtectedInstall $VersionNew
    Assert-TrayRuns 'Not exactly one tray, the new one, runs after the update.'
    Assert ((Get-FileHash (Join-Path $data 'host.json')).Hash -eq $configHash) 'The update rewrote host.json.'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'device-key.bin')) -eq 'synthetic key material') 'The device key changed.'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'pairings.json')) -eq '{"synthetic":true}') 'Pairings changed.'
    Done

    Step 'L4 uninstall removes it'
    Get-InstalledTray | Stop-Process -Force
    Assert ((Start-Process -FilePath (Join-Path $setupDir 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru).ExitCode -eq 0) 'Uninstall failed.'
    Assert (-not (Test-Path -LiteralPath $bp)) 'Program Files\BubblePlay is still there.'
    foreach ($task in 'AdminAgent', 'TrayAtLogon') { Assert (-not (Test-TaskExists $task)) "Scheduled task $task is still registered." }
    Done
    Write-Host 'Legacy update scenarios passed.'
}
catch {
    Write-Host "::error::$($_.Exception.Message)"
    Get-ChildItem -LiteralPath $logDir -File -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "== $($_.Name)"; Get-Content $_.FullName -Tail 40 | ForEach-Object { $_ -replace [regex]::Escape($token), '<token>' } }
    $setupLog = Join-Path $data 'logs\setup.log'
    if (Test-Path $setupLog) { Write-Host '== setup.log'; Get-Content $setupLog -Tail 20 }
    throw
}

exit 0
