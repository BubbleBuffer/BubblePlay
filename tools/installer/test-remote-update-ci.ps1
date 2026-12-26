#Requires -Version 7.0
<#
.SYNOPSIS
    An Admin mode update started during a session, and what setup does with a new version that does not come online.
.DESCRIPTION
    DISPOSABLE GITHUB-HOSTED RUNNER ONLY (it installs and uninstalls BubblePlay for real). The packages are the ones of
    test-update-ci.ps1 (the host's `update-test` feature). The runner has no relay: a tray of that build counts as
    registered when its version is listed in test-online.json, and holds the same mutex as it would with a relay. The
    installer is started by hand, as a person in the session would. The UAC prompt does not appear on the runner.

    Checked, each case against the others as its control: nothing is stopped or changed while the session runs, a
    session that drops for a few seconds included; a new version that never comes online after an old one that was
    online is rolled back; one whose tray does not even run is rolled back whatever the old one said; one whose
    registration fails is rolled back, also when the old version's own registration then fails; an update that cannot
    replace a file leaves the old version running; one that comes online is kept and leaves no backups.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$InstallerA,
    [Parameter(Mandatory)][string]$InstallerB,
    [Parameter(Mandatory)][string]$VersionA,
    [Parameter(Mandatory)][string]$VersionB
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This test installs and removes BubblePlay for real. It runs only on a GitHub-hosted runner, never on a developer PC.'
}
$env:BUBBLEPLAY_SETUP_CI_ELEVATED_PARENT = '1'
$bp = Join-Path $env:ProgramFiles 'BubblePlay'
$adminCopies = Join-Path $env:ProgramFiles 'BubblePlay Setup'
$data = Join-Path $env:LOCALAPPDATA 'BubblePlay'
$onlineFile = Join-Path $data 'update\test-online.json'
$setupDir = Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay Setup'
$logDir = Join-Path $env:RUNNER_TEMP 'remote-update-logs'
New-Item -ItemType Directory -Force -Path $logDir | Out-Null
$scenario = ''
$rolledBack = 'The new version did not come online. The previous version is back.'
# Read by a hook of the CI scripts (tools/ci-script-variant.ps1): the versions whose registration fails.
$failRegistration = Join-Path $env:ProgramData 'BUBBLEPLAY_SETUP_CI_REGISTRATION.txt'
function Assert([bool]$Condition, [string]$Message) { if (-not $Condition) { throw "[$scenario] $Message" } }
function Step([string]$Name) { $script:scenario = $Name; Write-Host "::group::$Name" }
function Done { Write-Host '::endgroup::' }
function Wait-Until([scriptblock]$Condition, [int]$Seconds, [string]$What) {
    $end = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $end) {
        $result = & $Condition
        if ($result) { return $result }
        Start-Sleep -Milliseconds 300
    }
    throw "[$scenario] Timed out after $Seconds s waiting for $What."
}
function Test-Online {
    $mutex = $null
    if ([Threading.Mutex]::TryOpenExisting('Local\BubblePlay.Tray.RelayOnline', [ref]$mutex)) { $mutex.Dispose(); return $true }
    return $false
}
function Set-OnlineVersions([string[]]$Versions) { ConvertTo-Json -InputObject @($Versions) | Set-Content -LiteralPath $onlineFile -Encoding utf8NoBOM }
function Get-InstalledVersion {
    $path = Join-Path $bp 'release-manifest.json'
    if (-not (Test-Path -LiteralPath $path)) { return $null }
    return [string](Get-Content -LiteralPath $path -Raw | ConvertFrom-Json).version
}
function Get-Installed([string]$Name) { @(Get-Process $Name -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith("$bp\", [StringComparison]::OrdinalIgnoreCase) }) }
# Everything an update must leave as it was when it is taken back.
function Get-Snapshot {
    $lines = @(Get-ChildItem -LiteralPath $bp -Recurse -File -Force | Get-FileHash | ForEach-Object { "$($_.Path) $($_.Hash)" } | Sort-Object)
    foreach ($name in 'host.json', 'device-key.bin', 'pairings.json') { $lines += "$name $((Get-FileHash -LiteralPath (Join-Path $data $name)).Hash)" }
    foreach ($task in Get-ScheduledTask -TaskPath '\BubblePlay\' | Sort-Object TaskName) { $lines += "task $($task.TaskName) $(($task.Actions | ForEach-Object { "$($_.Execute) $($_.Arguments)" }) -join ';') $($task.Principal.RunLevel)" }
    $lines += "admin mode $((Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\BubblePlay' -ErrorAction SilentlyContinue | Select-Object -ExpandProperty AdminMode -ErrorAction SilentlyContinue))"
    return $lines
}
function Assert-Same($Before, [string]$Message) {
    $difference = @(Compare-Object $Before (Get-Snapshot) | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" })
    Assert ($difference.Count -eq 0) "$Message`n$($difference -join "`n")"
}
function Start-Installer([string]$Path) {
    $script:installerLog = Join-Path $logDir "$($scenario.Split(' ')[0]).log"
    return Start-Process -FilePath $Path -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$script:installerLog" -PassThru
}
function Wait-Installer($Process) {
    Wait-Until { $Process.HasExited } 480 'the installer to end' | Out-Null
    Write-Host "installer exit code $($Process.ExitCode)"
    return $Process.ExitCode
}
function Assert-RolledBack([int]$Code, $Before, [string]$Text = $rolledBack) {
    Assert ($Code -ne 0) 'An update that was taken back reported success.'
    Assert ([bool](Select-String -LiteralPath $script:installerLog -SimpleMatch $Text -Quiet)) "The installer does not say: $Text"
    Assert-Same $Before 'The rollback did not bring everything back:'
    Wait-Until { @(Get-Installed 'bubbleplay_tray').Count -eq 1 -and @(Get-Installed 'bubbleplay-host').Count -eq 1 } 30 'the previous tray and its host to run' | Out-Null
    Start-Sleep -Seconds 3
    Assert (@(Get-Process bubbleplay_tray -ErrorAction SilentlyContinue).Count -eq 1) 'Not exactly one tray runs after the rollback.'
}

try {
    Step 'R1 install the older version and start it through its logon task'
    $tokenBytes = New-Object byte[] 30; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($tokenBytes)
    $env:BUBBLEPLAY_SETUP_TOKEN = 'CI' + [Convert]::ToBase64String($tokenBytes).Replace('+', 'a').Replace('/', 'b').Replace('=', 'c')
    try { $p = Start-Process -FilePath $InstallerA -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/NOLAUNCH', '/ADMINMODE', '/RELAY=https://relay.ci.invalid', "/LOG=$(Join-Path $logDir 'R1.log')" -Wait -PassThru }
    finally { Remove-Item Env:\BUBBLEPLAY_SETUP_TOKEN -ErrorAction SilentlyContinue }
    Assert ($p.ExitCode -eq 0) "The older version did not install (exit code $($p.ExitCode))."
    [IO.File]::WriteAllText((Join-Path $data 'device-key.bin'), 'synthetic key material')
    [IO.File]::WriteAllText((Join-Path $data 'pairings.json'), '{"synthetic":true}')
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $onlineFile) | Out-Null
    Set-OnlineVersions $VersionA
    & schtasks.exe /run /tn '\BubblePlay\TrayAtLogon' | Out-Host
    Wait-Until { Test-Online } 60 'the older version to be online' | Out-Null
    $before = Get-Snapshot
    Done

    Step 'R2 an update started in a session waits for its end; the new version stays offline and is taken back'
    $tray = @(Get-Installed 'bubbleplay_tray')[0]
    $session = New-Object Threading.Mutex($false, 'Local\BubblePlay.Tray.HostSession')
    try {
        $p = Start-Installer $InstallerB
        Wait-Until { @(Get-ChildItem -LiteralPath $adminCopies -Directory -ErrorAction SilentlyContinue).Count } 120 'the administrator phase' | Out-Null
        Start-Sleep -Seconds 25
        # A network drop: the session is gone for less than the quiet period.
        $session.Dispose(); Start-Sleep -Seconds 6
        $session = New-Object Threading.Mutex($false, 'Local\BubblePlay.Tray.HostSession')
        Start-Sleep -Seconds 20
        Assert (-not $p.HasExited) 'The installer did not wait for the session.'
        Assert (-not $tray.HasExited) 'The tray was stopped during the session.'
        Assert-Same $before 'Something changed during the session:'
    }
    finally { $session.Dispose() }
    $ended = Get-Date
    Wait-Until { $tray.HasExited } 120 'the update to go on after the session' | Out-Null
    Assert (((Get-Date) - $ended).TotalSeconds -ge 14) 'The update went on before the session had been over for 15 s.'
    Wait-Until { (Get-InstalledVersion) -eq $VersionB } 120 'the new version' | Out-Null
    Assert-RolledBack (Wait-Installer $p) $before
    Wait-Until { Test-Online } 60 'the previous version to be online again' | Out-Null
    Done

    Step 'R3 a new version whose tray does not run is taken back, although the old one never said it was online'
    Set-OnlineVersions @()
    Wait-Until { -not (Test-Online) } 30 'the older version to be offline' | Out-Null
    $p = Start-Installer $InstallerB
    Wait-Until { (Get-InstalledVersion) -eq $VersionB -and @(Get-Installed 'bubbleplay_tray').Count } 180 'the new tray' | Out-Null
    # Setup asks for the tray again for 15 s while none runs, so it is stopped for longer than that.
    $end = (Get-Date).AddSeconds(25)
    while ((Get-Date) -lt $end) { Get-Installed 'bubbleplay_tray' | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 200 }
    Assert-RolledBack (Wait-Installer $p) $before
    Done

    Step 'R4 a new version whose registration fails is taken back'
    Set-Content -LiteralPath $failRegistration -Value $VersionB
    Assert-RolledBack (Wait-Installer (Start-Installer $InstallerB)) $before 'The new version could not be set up (CI: the registration fails). The previous version is back.'
    Done

    Step 'R5 the old version starts although its own registration fails after the rollback'
    Set-Content -LiteralPath $failRegistration -Value $VersionA, $VersionB
    Assert-RolledBack (Wait-Installer (Start-Installer $InstallerB)) $before 'The previous version is back. Its registration did not finish (CI: the registration fails); run setup again.'
    Remove-Item -LiteralPath $failRegistration
    Done

    Step 'R6 an update that cannot replace a file starts the old version again'
    $tray = @(Get-Installed 'bubbleplay_tray')[0]
    $held = [IO.File]::Open((Join-Path $bp 'QUICKSTART.md'), 'Open', 'Read', 'None')
    try { $code = Wait-Installer (Start-Installer $InstallerB) } finally { $held.Dispose() }
    Assert $tray.HasExited 'The update failed before it stopped the tray, so this shows nothing.'
    Assert-RolledBack $code $before 'the previous installation was restored'
    Done

    Step 'R7 a new version that comes online is kept, without backups'
    Set-OnlineVersions $VersionA, $VersionB
    Wait-Until { Test-Online } 30 'the older version to be online' | Out-Null
    Assert ((Wait-Installer (Start-Installer $InstallerB)) -eq 0) 'The update failed.'
    Assert ((Get-InstalledVersion) -eq $VersionB) "The installed version is $(Get-InstalledVersion), not $VersionB."
    Assert (@(Get-Installed 'bubbleplay_tray').Count -eq 1 -and (Test-Online)) 'The new tray is not running and online.'
    # Backups, the marker and admin-only package copies. The notes of the failed runs above go after a day.
    $left = @(Get-ChildItem -LiteralPath $bp -Recurse -File -Force | Where-Object { $_.Name -like '*.tmp' -or $_.Name -eq 'install-incomplete.json' }) + @(Get-ChildItem -LiteralPath $adminCopies -Directory -Force -ErrorAction SilentlyContinue)
    Assert ($left.Count -eq 0) "The update left files behind: $(($left | ForEach-Object { $_.FullName }) -join ', ')"
    $kept = Get-Snapshot | Where-Object { $_ -notlike "$bp*" }
    Assert (($kept -join "`n") -eq (($before | Where-Object { $_ -notlike "$bp*" }) -join "`n")) 'Configuration, key, pairings, tasks or Admin mode changed.'
    Done

    Step 'R8 uninstall'
    Get-Installed 'bubbleplay_tray' | Stop-Process -Force
    Assert ((Start-Process -FilePath (Join-Path $setupDir 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/REMOVEDATA' -Wait -PassThru).ExitCode -eq 0) 'Uninstall failed.'
    Done
    Write-Host 'The remote update scenarios passed.'
}
catch {
    Write-Host '--- diagnostics ---'
    Write-Host "online: $(Test-Online); version: $(Get-InstalledVersion); session $((Get-Process -Id $PID).SessionId)"
    Get-Process bubbleplay* -ErrorAction SilentlyContinue | Format-Table Id, Name, SessionId, Path | Out-Host
    & schtasks.exe /query /tn '\BubblePlay\TrayAtLogon' /v /fo list | Out-Host
    foreach ($file in @(Get-ChildItem -LiteralPath $logDir -File) + @(Get-ChildItem (Join-Path $data 'logs') -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -like 'tray-*' -or $_.Name -eq 'setup.log' })) { Write-Host "== $($file.Name)"; Get-Content -LiteralPath $file.FullName -Tail 50 }
    throw
}
exit 0
