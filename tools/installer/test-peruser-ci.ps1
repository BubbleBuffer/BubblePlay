#Requires -Version 7.0
<#
.SYNOPSIS
    Per-user install, update and uninstall without administrator rights, and the switch to and from Admin mode.
.DESCRIPTION
    DISPOSABLE GITHUB-HOSTED RUNNER ONLY (it creates a local user and installs for real).
    The runner account is an administrator, so "no elevation" is proven with a second, standard local user: the
    installer runs as that user, which cannot be elevated here, so any administrator request makes the run fail.
    The negative control runs the Admin mode install as the same standard user and must fail, which shows the
    harness would notice a setup that asks for elevation. A refused staged file (the CI tamper switch, which exists
    only on this runner) is checked in both modes. Then, as the runner account, the install is switched to Admin
    mode and back, pairings and keys must survive, and an Admin mode install must update in place.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$InstallerV1,
    [Parameter(Mandatory)][string]$InstallerV2,
    [Parameter(Mandatory)][string]$VersionV1,
    [Parameter(Mandatory)][string]$VersionV2,
    # CI-only build of the first version whose per-user script asks for administrator rights once (the negative control)
    [string]$InstallerElevationVariant
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This test creates a user and installs for real. It runs only on a GitHub-hosted runner, never on a developer PC.'
}
$share = Join-Path $env:SystemDrive 'bp-ci'
$std = 'bpstd'
$pf = Join-Path $env:ProgramFiles 'BubblePlay'
$scenario = ''
function Assert([bool]$Condition, [string]$Message) { if (-not $Condition) { throw "[$scenario] $Message" } }
$results = [ordered]@{}
$failures = [Collections.Generic.List[string]]::new()
$script:failed = $false
# Every scenario runs on its own: a failure is recorded and the next one still runs. A scenario that needs the state an
# earlier one leaves is marked "not run" with the reason when that one did not pass. The suite reports all of them at the end.
function Step([string]$Name, [string[]]$Needs, [scriptblock]$Body) {
    $id = ($Name -split ' ')[0]
    $script:scenario = $Name
    Write-Host "::group::$Name"
    $missing = @($Needs | Where-Object { $results[$_] -ne 'passed' })
    if ($missing) { $results[$id] = 'not run'; Write-Host "NOT RUN: needs $($missing -join ', ') to pass first."; Write-Host '::endgroup::'; return }
    $script:notRun = $false
    try { . $Body; $results[$id] = $(if ($script:notRun) { 'not run' } else { 'passed' }) }
    catch { $results[$id] = 'FAILED'; $failures.Add("[$Name] $($_.Exception.Message)"); Write-Host "::error::$($_.Exception.Message)"; Write-Host $_.ScriptStackTrace }
    Write-Host '::endgroup::'
}

. (Join-Path $PSScriptRoot 'stage-probe.ps1')
# --- the limited user ------------------------------------------------------------------------------------------
New-Item -ItemType Directory -Force -Path $share | Out-Null
& icacls.exe $share /grant 'Users:(OI)(CI)M' | Out-Null
foreach ($name in $InstallerV1, $InstallerV2) { Copy-Item -LiteralPath $name -Destination $share -Force }
$v1 = Join-Path $share (Split-Path -Leaf $InstallerV1); $v2 = Join-Path $share (Split-Path -Leaf $InstallerV2)
$bytes = New-Object byte[] 24; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$secret = ConvertTo-SecureString ('Aa1!' + [Convert]::ToBase64String($bytes).Replace('+', 'x').Replace('/', 'y')) -AsPlainText -Force
if (Get-LocalUser -Name $std -ErrorAction SilentlyContinue) { Remove-LocalUser -Name $std }
New-LocalUser -Name $std -Password $secret -PasswordNeverExpires | Out-Null
Add-LocalGroupMember -Group 'Users' -Member $std
$cred = [pscredential]::new($std, $secret)
Assert (-not (Get-LocalGroupMember -Group 'Administrators' | Where-Object { $_.Name -like "*\$std" })) 'The test user must not be an administrator.'

@'
param([string]$Exe, [string]$Out, [string]$Arguments, [string]$EnvPairs)
Start-Transcript -LiteralPath ($Out + '.transcript') -Force | Out-Null
try {
    Write-Host "whoami: $([Security.Principal.WindowsIdentity]::GetCurrent().Name) exe=$Exe args=$Arguments"
    # Start-Process -Credential hands the caller's environment on: the runner account's profile and temp folder. Point it at this user's own.
    $me = [Security.Principal.WindowsIdentity]::GetCurrent().Name.Split('\')[-1]
    $profileDir = Join-Path $env:SystemDrive "Users\$me"
    $env:USERNAME = $me; $env:USERPROFILE = $profileDir; $env:HOMEPATH = "\Users\$me"
    $env:LOCALAPPDATA = Join-Path $profileDir 'AppData\Local'; $env:APPDATA = Join-Path $profileDir 'AppData\Roaming'
    $env:TEMP = Join-Path $env:LOCALAPPDATA 'Temp'; $env:TMP = $env:TEMP
    New-Item -ItemType Directory -Force -Path $env:TEMP, $env:APPDATA | Out-Null
    Write-Host "temp=$env:TEMP localappdata=$env:LOCALAPPDATA"
    foreach ($pair in ($EnvPairs -split ',')) { if ($pair) { $k, $v = $pair.Split('=', 2); Set-Item -Path "Env:$k" -Value $v } }
    $p = Start-Process -FilePath $Exe -ArgumentList ($Arguments -split ',') -Wait -PassThru
    Set-Content -LiteralPath $Out -Value $p.ExitCode
    exit $p.ExitCode
} catch { Set-Content -LiteralPath ($Out + '.err') -Value ($_ | Out-String); exit 97 }
'@ | Set-Content -LiteralPath (Join-Path $share 'run-as.ps1') -Encoding UTF8
@'
param([string]$Out)
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$un = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$entries = @(Get-ChildItem $un -ErrorAction SilentlyContinue | Where-Object { (Get-ItemProperty $_.PSPath).PSObject.Properties['DisplayName'] -and (Get-ItemProperty $_.PSPath).DisplayName -eq 'BubblePlay' })
[pscustomobject]@{
    autostart = ($null -ne (Get-ItemProperty $run -Name BubblePlayTray -ErrorAction SilentlyContinue))
    entries   = $entries.Count
    version   = if ($entries.Count) { (Get-ItemProperty $entries[0].PSPath).DisplayVersion } else { '' }
} | ConvertTo-Json | Set-Content -LiteralPath $Out
'@ | Set-Content -LiteralPath (Join-Path $share 'facts.ps1') -Encoding UTF8

function Invoke-AsUser([string]$Script, [string[]]$ScriptArgs, [int]$Seconds = 240) {
    $pwsh = (Get-Command pwsh).Source
    $list = @('-NoProfile', '-File', (Join-Path $share $Script)) + @($ScriptArgs | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } })  # Start-Process joins the arguments without quoting
    $p = Start-Process -FilePath $pwsh -ArgumentList $list -Credential $cred -LoadUserProfile -WorkingDirectory $share -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $share 'as-out.txt') -RedirectStandardError (Join-Path $share 'as-err.txt')
    if (-not $p.WaitForExit($Seconds * 1000)) { & taskkill.exe /T /F /PID $p.Id | Out-Null; return -1 }  # a prompt that never ends counts as failure
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { foreach ($f in 'as-out.txt', 'as-err.txt') { Get-Content -LiteralPath (Join-Path $share $f) -ErrorAction SilentlyContinue | Select-Object -Last 30 | ForEach-Object { Write-Host "  $f - $_" } } }
    return $p.ExitCode
}
function Invoke-InstallerAsUser([string]$Installer, [string[]]$Switches, [string[]]$EnvPairs = @(), [int]$Seconds = 240) {
    $out = Join-Path $share 'exit.txt'; Remove-Item $out -ErrorAction SilentlyContinue
    $script:LastLog = Join-Path $share "install-$(Get-Random).log"
    Remove-Item -LiteralPath $setupLog -Force -ErrorAction SilentlyContinue
    $args2 = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/NOLAUNCH', "/LOG=$script:LastLog", '/RELAY=https://relay.ci.invalid') + $Switches
    $code = Invoke-AsUser 'run-as.ps1' (@('-Exe', $Installer, '-Out', $out, '-Arguments', ($args2 -join ',')) + $(if ($EnvPairs) { '-EnvPairs', ($EnvPairs -join ',') })) $Seconds
    Write-Host "installer (standard user) exit code $code"
    if ($code -ne 0) {
        if (Test-Path -LiteralPath ($out + '.transcript')) { Get-Content -LiteralPath ($out + '.transcript') -Tail 40 | ForEach-Object { Write-Host "  transcript: $_" } }
        Write-Host ('  exit.txt: ' + $(if (Test-Path -LiteralPath $out) { Get-Content -LiteralPath $out -Raw } else { '(not written)' }))  # evidence for a failed run: the wrapper's error and the installer's own log
        if (Test-Path -LiteralPath ($out + '.err')) { Write-Host (Get-Content -LiteralPath ($out + '.err') -Raw); Remove-Item ($out + '.err') }
        Get-ChildItem -LiteralPath $share -Filter 'install-*.log' | Sort-Object LastWriteTime | Select-Object -Last 1 | ForEach-Object { Get-Content -LiteralPath $_.FullName -Tail 40 | ForEach-Object { Write-Host "  log: $_" } }
    }
    return $code
}
function Get-UserFacts {
    $out = Join-Path $share 'facts.json'; Remove-Item $out -ErrorAction SilentlyContinue
    Assert ((Invoke-AsUser 'facts.ps1' @('-Out', $out) 60) -eq 0) 'Could not read the standard user registry.'
    return Get-Content -LiteralPath $out -Raw | ConvertFrom-Json
}
# the harness itself first: the standard user must be able to run a script and write beside it
$probe = Join-Path $share 'probe.json'
$probeCode = Invoke-AsUser 'facts.ps1' @('-Out', $probe) 60
Write-Host "harness probe exit code $probeCode; output file $(Test-Path -LiteralPath $probe)"
$tamperEnv = @('GITHUB_ACTIONS=true', 'RUNNER_ENVIRONMENT=github-hosted', 'BUBBLEPLAY_SETUP_CI_ELEVATED_PARENT=1')

# What the check for "no elevation" looks at: the exit code and the setup log (the text the setup scripts write when an administrator prompt fails).
# Setup writes this line to its log right before it asks for administrator rights (setup-package.ps1, Start-ElevatedPowerShell),
# whatever the answer to the prompt is: the test looks for the request, not for how it ended.
$setupLog = "C:\Users\$std\AppData\Local\BubblePlay\logs\setup.log"
function Get-ElevationLine { if (Test-Path -LiteralPath $setupLog) { Select-String -LiteralPath $setupLog -Pattern 'Requesting administrator rights' | Select-Object -First 1 -ExpandProperty Line } }
function Test-CleanPerUserRun([int]$Code) { ($Code -eq 0) -and -not (Get-ElevationLine) }

# --- helpers on the install --------------------------------------------------------------------------------------
function Get-Tree([string]$Root) {
    $map = [ordered]@{}
    if (Test-Path -LiteralPath $Root) { Get-ChildItem -LiteralPath $Root -Recurse -File -Force | Sort-Object FullName | ForEach-Object { $map[$_.FullName.Substring($Root.Length)] = (Get-FileHash -LiteralPath $_.FullName).Hash } }
    return $map
}
function Test-SameTree($A, $B) { (($A.Keys -join '|') -eq ($B.Keys -join '|')) -and (($A.Values -join '|') -eq ($B.Values -join '|')) }
function Test-TaskExists([string]$Name) { & schtasks.exe /query /tn "\BubblePlay\$Name" *> $null; return $LASTEXITCODE -eq 0 }
function Assert-UserLayout([string]$Home2, [string]$Version) {
    $dir = Join-Path $Home2 'AppData\Local\Programs\BubblePlay'
    foreach ($file in 'bubbleplay_tray.exe', 'bubbleplay-host.exe', 'setup-tray.ps1', 'uninstall-tray.ps1', 'release-manifest.json') { Assert (Test-Path -LiteralPath (Join-Path $dir $file)) "Missing $file in the user folder." }
    foreach ($file in 'bubbleplay_admin_agent.exe', 'bubbleplay_secure_helper.exe', 'stage-manifest.txt') { Assert (-not (Test-Path -LiteralPath (Join-Path $dir $file))) "$file must not be in the user folder." }
    Assert ([string](Get-Content (Join-Path $dir 'release-manifest.json') -Raw | ConvertFrom-Json).version -eq $Version) "The user folder is not version $Version."
    Assert (-not (Test-Path -LiteralPath $pf)) 'Program Files\BubblePlay exists in a per-user install.'
    foreach ($task in 'AdminAgent', 'SecureDesktop', 'AdminModeOff', 'TrayAtLogon') { Assert (-not (Test-TaskExists $task)) "Scheduled task $task exists in a per-user install." }
    return $dir
}

try {
    $home1 = "C:\Users\$std"
    $data1 = Join-Path $home1 'AppData\Local\BubblePlay'

    # Another local account may change this user's temp folder (some developer tools grant that to their sandbox accounts).
    # A non-elevated Inno Setup does not give its unpack folder a protected access list, so the old installer's payload
    # inherited that entry; the install and update below must unpack into a folder that carries no entry for it.
    $otherName = 'bpother'
    if (Get-LocalUser -Name $otherName -ErrorAction SilentlyContinue) { Remove-LocalUser -Name $otherName }
    New-LocalUser -Name $otherName -Password $secret -PasswordNeverExpires | Out-Null
    $userTemp = Join-Path $home1 'AppData\Local\Temp'
    & icacls.exe $userTemp /grant "${otherName}:(OI)(CI)M" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The grant on the standard user temp folder failed.' }
    $probeAllowed = @('S-1-5-18', 'S-1-5-32-544', (Get-LocalUser -Name $std).SID.Value)
    $probeRoots = @((Join-Path $data1 '*.stage'), (Join-Path $userTemp 'is-*.tmp\payload'))

    Step 'P0 Admin mode run as a user other than the desktop user is refused and changes nothing' @() {
    $code = Invoke-InstallerAsUser $v1 @('/ADMINMODE') @('BUBBLEPLAY_SETUP_TOKEN=CI-refusal-token-0123456789abcdef0123456789')
    Assert ($code -ne 0) 'Admin mode setup ran as a user other than the desktop user.'
    Assert ([bool](Select-String -LiteralPath $script:LastLog -Pattern 'the desktop belongs to' -Quiet)) 'The refusal does not name the desktop user mismatch.'
    Assert (-not (Test-Path -LiteralPath $pf)) 'The refused Admin mode setup left files in Program Files.'
    Assert (-not (Test-Path -LiteralPath (Join-Path $home1 'AppData\Local\Programs\BubblePlay'))) 'The refused Admin mode setup left a per-user install.'
    }
    Step 'P1 fresh per-user install as a standard user, no elevation' @() {
    $probe = Start-StageProbe $probeRoots $probeAllowed
    $code = Invoke-InstallerAsUser $v1 @() @('BUBBLEPLAY_SETUP_TOKEN=CI-per-user-token-0123456789abcdef0123456789')
    Receive-StageProbe $probe 'Standard user install'
    Assert ($code -eq 0) 'Per-user install failed as a standard user.'
    Assert (Test-CleanPerUserRun $code) 'The setup log of the per-user install holds an administrator request.'
    $script:dir1 = Assert-UserLayout $home1 $VersionV1
    $facts = Get-UserFacts
    Assert ($facts.autostart -and $facts.entries -eq 1 -and $facts.version -eq $VersionV1) 'Autostart or the single Apps & Features entry is wrong.'
    [IO.File]::WriteAllText((Join-Path $data1 'pairings.json'), '{"synthetic":true}')
    [IO.File]::WriteAllText((Join-Path $data1 'device-key.bin'), 'synthetic key material')
    }
    Step 'P1b negative control: the same check fails for a setup that asks for administrator rights' @('P1') {
    if (-not $InstallerElevationVariant) { Write-Host 'NOT RUN: no elevation variant installer was given.'; $script:notRun = $true }
    else {
        $variant = Join-Path $share (Split-Path -Leaf $InstallerElevationVariant); Copy-Item -LiteralPath $InstallerElevationVariant -Destination $variant -Force
        $treeBefore = Get-Tree (Join-Path $home1 'AppData\Local\Programs\BubblePlay')
        $code = Invoke-InstallerAsUser $variant @() @('BUBBLEPLAY_SETUP_TOKEN=CI-control-token-0123456789abcdef0123456789') 45
        Assert ($code -ne 0) 'The setup that asks for administrator rights succeeded as a standard user: this test cannot notice an elevation request.'
        $line = Get-ElevationLine
        Write-Host "negative control decisive line: $line"
        Assert ([bool]$line) 'The control failed, but the setup log holds no request for administrator rights: it failed for another reason.'
        Assert (-not (Test-CleanPerUserRun $code)) 'The per-user check passed for a setup that asks for administrator rights.'
        Assert (Test-SameTree $treeBefore (Get-Tree (Join-Path $home1 'AppData\Local\Programs\BubblePlay'))) 'The failed control changed the existing install.'
    }
    }
    Step 'P2 a swapped script or program is refused in the per-user mode' @('P1') {
    $before = Get-Tree $dir1
    $marker = Join-Path $env:ProgramData 'BubblePlay-ci-tamper-marker.txt'
    foreach ($tampered in 'setup-tray.ps1', 'setup-user.ps1', 'setup-peruser.ps1', 'bubbleplay-host.exe') {
        Remove-Item -LiteralPath $marker -Force -ErrorAction SilentlyContinue
        $code = Invoke-InstallerAsUser $v2 @() ($tamperEnv + "BUBBLEPLAY_SETUP_CI_TAMPER=$tampered")
        Assert ($code -ne 0) "An update whose staged $tampered changed must fail."
        Assert (-not (Test-Path -LiteralPath $marker)) "The swapped $tampered ran."
        Assert (Test-SameTree $before (Get-Tree $dir1)) "A changed staged $tampered still changed the installed files."
    }
    }
    Step 'P3 per-user update without a prompt keeps the mode, pairings and autostart' @('P1') {
    # The update starts during a session: a job that ends it later sees the old version until then.
    $session = New-Object Threading.Mutex($false, 'Local\BubblePlay.App.ViewerSession')
    $before = Get-Tree $dir1
    $probe = Start-StageProbe $probeRoots $probeAllowed
    $wait = Start-ThreadJob -ArgumentList $session, $dir1 -ScriptBlock {
        param($session, $dir)
        Start-Sleep -Seconds 45
        try { @(Get-ChildItem -LiteralPath $dir -Recurse -File -Force | ForEach-Object { (Get-FileHash -LiteralPath $_.FullName).Hash } | Sort-Object) -join '|' } finally { $session.Dispose() }
    }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $code = Invoke-InstallerAsUser $v2 @()
    $seconds = $clock.Elapsed.TotalSeconds
    Receive-StageProbe $probe 'Standard user update'
    $during = [string](Receive-Job $wait -Wait -AutoRemoveJob)
    Assert ($during -eq ((@($before.Values) | Sort-Object) -join '|')) 'The update changed the program folder during the session.'
    Assert ($seconds -ge 58) "The update ended after $([int]$seconds) s: it did not wait 15 s after the session."
    Assert ($code -eq 0) 'Per-user update failed as a standard user.'
    $script:dir1 = Assert-UserLayout $home1 $VersionV2
    Assert ([IO.File]::ReadAllText((Join-Path $data1 'pairings.json')) -eq '{"synthetic":true}') 'Pairings changed.'
    $facts = Get-UserFacts
    Assert ($facts.autostart -and $facts.entries -eq 1 -and $facts.version -eq $VersionV2) 'Autostart or the Apps & Features entry changed in the update.'
    }
    Step 'P4 per-user uninstall as a standard user keeps the data' @('P1') {
    $unins = Join-Path $home1 'AppData\Local\Programs\BubblePlay Setup\unins000.exe'
    Assert (Test-Path -LiteralPath $unins) 'The uninstaller is missing.'
    $out = Join-Path $share 'exit.txt'
    Assert ((Invoke-AsUser 'run-as.ps1' @('-Exe', $unins, '-Out', $out, '-Arguments', '/VERYSILENT,/SUPPRESSMSGBOXES,/NORESTART')) -eq 0) 'Per-user uninstall failed as a standard user.'
    for ($i = 0; $i -lt 90 -and (Test-Path -LiteralPath $dir1); $i++) { Start-Sleep -Seconds 1 }  # the uninstaller continues in a second process
    Assert (-not (Test-Path -LiteralPath $dir1)) 'The user folder is still there.'
    $facts = Get-UserFacts
    Assert (-not $facts.autostart -and $facts.entries -eq 0) 'Autostart or the Apps & Features entry is still there.'
    Assert (Test-Path -LiteralPath (Join-Path $data1 'pairings.json')) 'Uninstall removed the pairings.'
    }

    # --- the runner account (an administrator, told by the CI seam that its parent process may be elevated) ---
    $env:BUBBLEPLAY_SETUP_CI_ELEVATED_PARENT = '1'
    $data = Join-Path $env:LOCALAPPDATA 'BubblePlay'
    $userDir = Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay'
    $unRoot = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
    function Install([string]$Path, [string[]]$Switches) {
        $ownToken = $false
        if (-not $env:BUBBLEPLAY_SETUP_TOKEN) { $env:BUBBLEPLAY_SETUP_TOKEN = 'CI-runner-token-0123456789abcdef0123456789'; $ownToken = $true }  # a first install needs one; the installer removes it from its own environment
        $p = Start-Process -FilePath $Path -ArgumentList (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/NOLAUNCH', "/LOG=$(Join-Path $share "admin-$(Get-Random).log")", '/RELAY=https://relay.ci.invalid') + $Switches) -Wait -PassThru
        if ($ownToken) { Remove-Item Env:\BUBBLEPLAY_SETUP_TOKEN -ErrorAction SilentlyContinue }
        return $p.ExitCode
    }
    function Assert-OneEntry([string]$Version) {
        $n = @(Get-ChildItem $unRoot | Where-Object { (Get-ItemProperty $_.PSPath).PSObject.Properties['DisplayName'] -and (Get-ItemProperty $_.PSPath).DisplayName -eq 'BubblePlay' })
        Assert ($n.Count -eq 1 -and (Get-ItemProperty $n[0].PSPath).DisplayVersion -eq $Version) 'Expected one Apps & Features entry at the installed version.'
        Assert ($null -ne (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name BubblePlayTray -ErrorAction SilentlyContinue)) 'The single autostart entry is missing.'
    }
    function Assert-Machine([string]$Version) {
        Assert ([string](Get-Content (Join-Path $pf 'release-manifest.json') -Raw | ConvertFrom-Json).version -eq $Version) "Program Files is not version $Version."
        foreach ($task in 'AdminAgent', 'TrayAtLogon') { Assert (Test-TaskExists $task) "Scheduled task $task is missing." }
        Assert (-not (Test-Path -LiteralPath $userDir)) 'The per-user folder is still there next to the protected install.'
        Assert-OneEntry $Version
    }
    # Every runner scenario starts from nothing: whatever an earlier one left is uninstalled first.
    function Reset-Runner {
        $u = Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay Setup\unins000.exe'
        if (Test-Path -LiteralPath $u) { [void](Start-Process -FilePath $u -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/REMOVEDATA' -Wait -PassThru) }
        for ($i = 0; $i -lt 60 -and ((Test-Path -LiteralPath $userDir) -or (Test-Path -LiteralPath $pf)); $i++) { Start-Sleep -Seconds 1 }
    }
    function Assert-Kept { Assert ([IO.File]::ReadAllText((Join-Path $data 'pairings.json')) -eq '{"synthetic":true}' -and [IO.File]::ReadAllText((Join-Path $data 'device-key.bin')) -eq 'synthetic key material') 'Pairings or the device key changed.' }

    Step 'M1 per-user install, then switch Admin mode on (one prompt, a move to Program Files)' @() {
    Reset-Runner
    $env:BUBBLEPLAY_SETUP_TOKEN = 'CI-switch-token-0123456789abcdef0123456789'
    try { Assert ((Install $v1 @()) -eq 0) 'Per-user install failed.' } finally { Remove-Item Env:\BUBBLEPLAY_SETUP_TOKEN -ErrorAction SilentlyContinue }
    [void](Assert-UserLayout $env:USERPROFILE $VersionV1)
    [IO.File]::WriteAllText((Join-Path $data 'pairings.json'), '{"synthetic":true}')
    [IO.File]::WriteAllText((Join-Path $data 'device-key.bin'), 'synthetic key material')
    Assert ((Install $v2 @('/ADMINMODE')) -eq 0) 'Switching Admin mode on failed.'
    Assert-Machine $VersionV2; Assert-Kept
    }
    Step 'M2 switch Admin mode off (one prompt, a move to the user folder)' @('M1') {
    Assert ((Install $v2 @('/NOADMINMODE')) -eq 0) 'Switching Admin mode off failed.'
    [void](Assert-UserLayout $env:USERPROFILE $VersionV2)
    Assert-OneEntry $VersionV2; Assert-Kept
    }
    Step 'M3 an Admin mode install updates in place and keeps its mode' @() {
    Reset-Runner
    Assert ((Install $v1 @('/ADMINMODE')) -eq 0) 'The Admin mode install failed.'
    Assert-Machine $VersionV1
    New-Item -ItemType Directory -Force -Path $data | Out-Null
    [IO.File]::WriteAllText((Join-Path $data 'pairings.json'), '{"synthetic":true}')
    [IO.File]::WriteAllText((Join-Path $data 'device-key.bin'), 'synthetic key material')
    Assert ((Install $v2 @()) -eq 0) 'The update of an Admin mode install failed.'
    Assert-Machine $VersionV2; Assert-Kept
    }
    Step 'M4 uninstall removes both parts' @() {
    Reset-Runner
    Assert ((Install $v2 @('/ADMINMODE')) -eq 0) 'The Admin mode install failed.'
    $unins = Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay Setup\unins000.exe'
    Assert ((Start-Process -FilePath $unins -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/REMOVEDATA' -Wait -PassThru).ExitCode -eq 0) 'Uninstall failed.'
    Assert (-not (Test-Path -LiteralPath $pf) -and -not (Test-Path -LiteralPath $userDir) -and -not (Test-Path -LiteralPath $data)) 'Files are left after the uninstall.'
    foreach ($task in 'AdminAgent', 'SecureDesktop', 'AdminModeOff', 'TrayAtLogon') { Assert (-not (Test-TaskExists $task)) "Scheduled task $task is still registered." }
    }
    Step 'M5 a session that starts while the removal prompt is open leaves the protected install whole' @() {
    Reset-Runner
    Assert ((Install $v2 @('/ADMINMODE')) -eq 0) 'The Admin mode install failed.'
    Assert-Machine $VersionV2
    $files = @(Get-ChildItem -LiteralPath $pf -Recurse -File | ForEach-Object FullName)
    $env:BUBBLEPLAY_SETUP_CI_SESSION = '1'  # the CI copy opens the session mutex after setup's first check, before the prompt
    try { $code = Install $v2 @('/NOADMINMODE') } finally { Remove-Item Env:\BUBBLEPLAY_SETUP_CI_SESSION -ErrorAction SilentlyContinue }
    Assert ($code -ne 0) 'Setup went on although a session started while the prompt was open.'
    Assert-Machine $VersionV2
    $missing = @($files | Where-Object { -not (Test-Path -LiteralPath $_) })
    Assert ($missing.Count -eq 0) "Files of the protected install were removed: $($missing -join ', ')"
    foreach ($task in 'AdminAgent', 'SecureDesktop', 'AdminModeOff', 'TrayAtLogon') { Assert (Test-TaskExists $task) "Scheduled task $task was removed." }
    }
    Write-Host '--- per-user scenarios ---'
    foreach ($k in $results.Keys) { Write-Host ("{0,-4} {1}" -f $k, $results[$k]) }
    if ($failures.Count) { $failures | ForEach-Object { Write-Host "::error::$_" }; $script:failed = $true } else { Write-Host 'All per-user scenarios passed.' }
}
catch {
    Get-ChildItem -LiteralPath $share -Filter '*.log' -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "== $($_.Name)"; Get-Content $_.FullName -Tail 40 }
    throw
}
finally { if (Get-LocalUser -Name 'bpother' -ErrorAction SilentlyContinue) { Remove-LocalUser -Name 'bpother' }; if (Get-LocalUser -Name $std -ErrorAction SilentlyContinue) { Remove-LocalUser -Name $std } }
if ($script:failed) { exit 1 }
exit 0
