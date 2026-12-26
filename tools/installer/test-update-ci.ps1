#Requires -Version 7.0
<#
.SYNOPSIS
    One whole update, start to finish, on a disposable CI runner: the installed tray finds a newer signed
    release, downloads and verifies it, takes the click, runs the installer and comes back as the new version.
.DESCRIPTION
    DISPOSABLE GITHUB-HOSTED RUNNER ONLY (it installs and uninstalls BubblePlay for real). The packages are built
    from the host's `update-test` feature: that tray trusts one extra key, made in this script and never anything
    real, and fetches from a loopback server this script runs. The click goes through the update pipe, the same
    pipe the app uses (the test build accepts any process of the same user as the client; the installed-app check
    has its own unit test). What the runner cannot show is the UAC prompt: the runner account is already an
    administrator, so the elevated phase starts without one. That prompt is the owner's check on a real PC.

    Checked: an update signed by an unknown key and one signed with a wrong signature are refused and nothing is
    downloaded or started; a setup that gives up waiting for a session changes nothing and the click works again; a
    second click while the installer runs starts nothing; afterwards the new version runs (no version is ever online
    here, so setup keeps it and logs that it was not confirmed: test-remote-update-ci.ps1 has the rollback), configuration,
    device key and pairings are kept, autostart is as before and state.json shows no leftover update.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$InstallerA,
    [Parameter(Mandatory)][string]$InstallerB,
    [Parameter(Mandatory)][string]$VersionA,
    [Parameter(Mandatory)][string]$VersionB,
    [Parameter(Mandatory)][string]$Tool
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This test installs and removes BubblePlay for real. It runs only on a GitHub-hosted runner, never on a developer PC.'
}
$env:BUBBLEPLAY_SETUP_CI_ELEVATED_PARENT = '1'
$bp = Join-Path $env:ProgramFiles 'BubblePlay'
$data = Join-Path $env:LOCALAPPDATA 'BubblePlay'
$updateDir = Join-Path $data 'update'
$setupDir = Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay Setup'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$work = Join-Path $env:RUNNER_TEMP 'update-e2e'
$serve = Join-Path $work 'serve'
$logDir = Join-Path $work 'logs'
$signScript = Join-Path $PSScriptRoot '..\sign-update-manifest.ps1'
New-Item -ItemType Directory -Force -Path $serve, $logDir | Out-Null
$scenario = ''
$server = $null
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

function New-TestKey([string]$Name) {
    $file = Join-Path $work "$Name.key"
    $line = & $Tool keygen --out $file | Where-Object { $_ -like 'public-key-base64=*' }
    if ($LASTEXITCODE -ne 0 -or -not $line) { throw 'keygen failed' }
    return [pscustomobject]@{ Seed = (Get-Content -LiteralPath $file -Raw).Trim(); Public = $line.Substring('public-key-base64='.Length).Trim() }
}
function Publish-Manifest($Key, [string]$KeyId) {
    $env:BP_UPDATE_SIGNING_KEY = $Key.Seed
    try {
        & $signScript -Tool $Tool -Installer (Join-Path $serve "BubblePlay-Setup-$VersionB.exe") -Version $VersionB -KeyId $KeyId -PublicKey $Key.Public -Out (Join-Path $serve 'update-manifest.json')
    }
    finally { Remove-Item Env:\BP_UPDATE_SIGNING_KEY -ErrorAction SilentlyContinue }
}
function Send-UpdateCommand([string]$Command) {
    $pipe = New-Object IO.Pipes.NamedPipeClientStream('.', "bubbleplay-update-v1-$($env:USERNAME.ToLowerInvariant())", [IO.Pipes.PipeDirection]::Out)
    try {
        $pipe.Connect(15000)
        $bytes = [Text.Encoding]::ASCII.GetBytes("$Command`n")
        $pipe.Write($bytes, 0, $bytes.Length)
        $pipe.Flush()
    }
    finally { $pipe.Dispose() }
}
function Get-UpdateState {
    $path = Join-Path $updateDir 'state.json'
    if (-not (Test-Path -LiteralPath $path)) { return $null }
    try { return Get-Content -LiteralPath $path -Raw | ConvertFrom-Json } catch { return $null }
}
function Get-InstalledVersion {
    $path = Join-Path $bp 'release-manifest.json'
    if (-not (Test-Path -LiteralPath $path)) { return $null }
    return [string](Get-Content -LiteralPath $path -Raw | ConvertFrom-Json).version
}
function Get-InstallerChildren([int]$ParentId) {
    @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$ParentId" -ErrorAction SilentlyContinue | Where-Object { $_.Name -like 'BubblePlay-Setup-*' })
}
function Get-InstalledTray { @(Get-Process bubbleplay_tray -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($bp, [StringComparison]::OrdinalIgnoreCase) }) }
function Assert-NothingDownloaded {
    Assert (@(Get-ChildItem -LiteralPath $updateDir -Filter 'BubblePlay-Setup-*' -ErrorAction SilentlyContinue).Count -eq 0) 'An installer was kept although the manifest was refused.'
    Assert (-not (Test-Path -LiteralPath (Join-Path $updateDir 'manifest.json'))) 'A refused manifest was kept.'
}
function Show-Diagnostics {
    Write-Host '--- diagnostics ---'
    $state = Join-Path $updateDir 'state.json'
    if (Test-Path $state) { Write-Host '== state.json'; Get-Content $state -Raw }
    if (Test-Path $updateDir) { Write-Host '== update folder'; Get-ChildItem $updateDir | Format-Table Name, Length }
    Get-ChildItem (Join-Path $data 'logs') -Filter 'tray-*' -ErrorAction SilentlyContinue | Select-Object -Last 1 | ForEach-Object { Write-Host "== $($_.Name)"; Get-Content $_.FullName -Tail 60 }
    $receipts = Join-Path $data 'receipts'
    if (Test-Path $receipts) { Get-ChildItem $receipts -File | Select-Object -Last 2 | ForEach-Object { Write-Host "== $($_.Name)"; Get-Content $_.FullName -Raw } }
    Get-ChildItem $logDir -File -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "== $($_.Name)"; Get-Content $_.FullName -Tail 30 }
}

try {
    $goodKey = New-TestKey 'good'
    $otherKey = New-TestKey 'other'

    Step 'U1 install the older version'
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    $tokenBytes = New-Object byte[] 30; $rng.GetBytes($tokenBytes)
    $env:BUBBLEPLAY_SETUP_TOKEN = 'CI' + [Convert]::ToBase64String($tokenBytes).Replace('+', 'a').Replace('/', 'b').Replace('=', 'c')
    try {
        $p = Start-Process -FilePath $InstallerA -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/NOLAUNCH', '/ADMINMODE', '/RELAY=https://relay.ci.invalid', "/LOG=$(Join-Path $logDir 'install-a.log')" -Wait -PassThru
    }
    finally { Remove-Item Env:\BUBBLEPLAY_SETUP_TOKEN -ErrorAction SilentlyContinue }
    Assert ($p.ExitCode -eq 0) "The older version did not install (exit code $($p.ExitCode))."
    Assert ((Get-InstalledVersion) -eq $VersionA) "Installed version is not $VersionA."
    [IO.File]::WriteAllText((Join-Path $data 'device-key.bin'), 'synthetic key material')
    [IO.File]::WriteAllText((Join-Path $data 'pairings.json'), '{"synthetic":true}')
    $configHash = (Get-FileHash (Join-Path $data 'host.json')).Hash
    $runBefore = (Get-ItemProperty -Path $runKey -Name BubblePlayTray -ErrorAction SilentlyContinue)
    Assert ($null -ne $runBefore) 'Autostart is not set after the install.'
    Done

    Step 'U2 start the installed tray against the local server'
    Copy-Item -LiteralPath $InstallerB -Destination (Join-Path $serve "BubblePlay-Setup-$VersionB.exe")
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $listener.Start(); $port = $listener.LocalEndpoint.Port; $listener.Stop()
    $server = Start-Job -ArgumentList $serve, $port -ScriptBlock {
        param($dir, $port)
        $l = [Net.HttpListener]::new(); $l.Prefixes.Add("http://127.0.0.1:$port/"); $l.Start()
        while ($true) {
            $c = $l.GetContext()
            $path = Join-Path $dir ([IO.Path]::GetFileName($c.Request.Url.AbsolutePath))
            if ((Split-Path -Leaf $path) -and (Test-Path -LiteralPath $path -PathType Leaf)) {
                $bytes = [IO.File]::ReadAllBytes($path); $c.Response.StatusCode = 200; $c.Response.ContentLength64 = $bytes.Length
                $c.Response.OutputStream.Write($bytes, 0, $bytes.Length)
            }
            else { $c.Response.StatusCode = 404 }
            $c.Response.Close()
        }
    }
    New-Item -ItemType Directory -Force -Path $updateDir | Out-Null
    @{ keyId = 'ci-test'; publicKey = $goodKey.Public; baseUrl = "http://127.0.0.1:$port" } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $updateDir 'test-source.json') -Encoding UTF8
    Publish-Manifest $otherKey 'ci-unknown'
    Start-Process -FilePath (Join-Path $bp 'bubbleplay_tray.exe') -WorkingDirectory $bp | Out-Null
    $state = Wait-Until { $s = Get-UpdateState; if ($s -and $s.status -eq 'idle') { $s } } 90 'the tray to publish its update state'
    Assert ($state.current -eq $VersionA) "The tray reports version $($state.current), not $VersionA."
    $tray = @(Get-InstalledTray)[0]
    Assert ($null -ne $tray) 'The installed tray is not running.'
    # The setting that turns the check off: no automatic check runs behind the scenarios, only the ones asked for.
    Send-UpdateCommand 'auto-off'
    Wait-Until { $s = Get-UpdateState; if ($s -and $s.autoCheck -eq $false) { $s } } 30 'the check setting to turn off' | Out-Null
    Done

    Step 'U3 updates the tray must refuse'
    foreach ($case in @(@{ Name = 'a key it does not know'; Key = $otherKey; Id = 'ci-unknown' }, @{ Name = 'a wrong signature under the known key id'; Key = $otherKey; Id = 'ci-test' })) {
        Write-Host "refusal: $($case.Name)"
        Publish-Manifest $case.Key $case.Id
        $before = (Get-UpdateState).lastCheckMs
        Send-UpdateCommand 'check'
        $refused = Wait-Until { $s = Get-UpdateState; if ($s -and $s.status -eq 'error' -and $s.lastCheckMs -ne $before) { $s } } 60 "the refusal of $($case.Name)"
        Assert ($null -eq $refused.available) 'A refused update is offered.'
        Assert-NothingDownloaded
        Send-UpdateCommand 'apply'
        Start-Sleep -Seconds 4
        Assert (@(Get-InstallerChildren $tray.Id).Count -eq 0) 'A click started an installer for a refused update.'
        Assert ((Get-InstalledVersion) -eq $VersionA) 'The installed version changed.'
    }
    Done

    Step 'U4 the tray finds, downloads and verifies the newer release'
    Publish-Manifest $goodKey 'ci-test'
    Send-UpdateCommand 'check'
    $ready = Wait-Until { $s = Get-UpdateState; if ($s -and $s.status -eq 'ready') { $s } } 120 'the verified update'
    Assert ($ready.available -eq $VersionB) "The tray offers $($ready.available), not $VersionB."
    $downloaded = Join-Path $updateDir "BubblePlay-Setup-$VersionB.exe"
    Assert ((Get-FileHash $downloaded).Hash -eq (Get-FileHash $InstallerB).Hash) 'The downloaded installer is not the published one.'
    Done

    Step 'U5 a session that does not end stops the update at its time limit, with nothing stopped or changed'
    $waitLimit = Join-Path $env:ProgramData 'BUBBLEPLAY_SETUP_CI_WAIT.txt'
    Set-Content -LiteralPath $waitLimit -Value 30  # seconds instead of 30 minutes; read by the CI copy of the scripts
    $treeBefore = (Get-ChildItem -LiteralPath $bp -Recurse -File -Force | Get-FileHash | ForEach-Object { "$($_.Path) $($_.Hash)" } | Sort-Object) -join "`n"
    $session = New-Object Threading.Mutex($false, 'Local\BubblePlay.Tray.HostSession')
    try {
        Send-UpdateCommand 'apply'
        $first = Wait-Until { @(Get-InstallerChildren $tray.Id) } 60 'the installer to start'
        $clock = [Diagnostics.Stopwatch]::StartNew()
        Wait-Until { -not (Get-Process -Id $first[0].ProcessId -ErrorAction SilentlyContinue) } 300 'the installer to end' | Out-Null
        Assert ($clock.Elapsed.TotalSeconds -ge 30) 'The installer ended before the time limit of the wait.'
    }
    finally { $session.Dispose(); Remove-Item -LiteralPath $waitLimit -Force }
    Assert (((Get-ChildItem -LiteralPath $bp -Recurse -File -Force | Get-FileHash | ForEach-Object { "$($_.Path) $($_.Hash)" } | Sort-Object) -join "`n") -eq $treeBefore) 'Setup changed the installed files although the session never ended.'
    Assert ((Get-InstalledVersion) -eq $VersionA) 'A failed setup changed the installed version.'
    Assert (-not (Test-Path -LiteralPath (Join-Path $bp 'install-incomplete.json'))) 'A failed setup left the incomplete marker.'
    Assert ($null -ne (Get-Process -Id $tray.Id -ErrorAction SilentlyContinue)) 'The old tray was stopped by a setup that failed.'
    Assert ((Get-FileHash (Join-Path $data 'host.json')).Hash -eq $configHash) 'A failed setup changed host.json.'
    $state = Get-UpdateState
    Assert ($state.status -eq 'ready' -and $state.available -eq $VersionB) "After a failed setup the tray shows '$($state.status)', not the update again."
    Done

    Step 'U6 the click works again; a second click does nothing; the tray comes back as the new version'
    $maxChildren = 0
    $seen = @{}
    Send-UpdateCommand 'apply'
    $clicks = 1
    $stopAt = (Get-Date).AddMinutes(8)
    $started = Get-Date
    while ((Get-Date) -lt $stopAt) {
        foreach ($child in Get-InstallerChildren $tray.Id) { $seen[[string]$child.ProcessId] = $true }
        $running = @(Get-InstallerChildren $tray.Id | Where-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }).Count
        if ($running -gt $maxChildren) { $maxChildren = $running }
        $elapsed = ((Get-Date) - $started).TotalSeconds
        if ($clicks -lt 4 -and $elapsed -gt (2 * $clicks) -and $running -gt 0 -and $null -ne (Get-Process -Id $tray.Id -ErrorAction SilentlyContinue)) {
            try { Send-UpdateCommand 'apply'; $clicks++ } catch { Write-Host "extra click not delivered: $($_.Exception.Message)"; $clicks = 4 }
        }
        if ((Get-InstalledVersion) -eq $VersionB -and $seen.Count -gt 0 -and @($seen.Keys | Where-Object { Get-Process -Id ([int]$_) -ErrorAction SilentlyContinue }).Count -eq 0) { break }
        Start-Sleep -Milliseconds 250
    }
    Assert ($seen.Count -ge 1) 'The click did not start the installer again.'
    Assert ($seen.Count -eq 1 -and $maxChildren -eq 1) "Extra clicks started more installers (seen $($seen.Count), at most $maxChildren at a time)."
    Assert ($clicks -ge 2) 'No second click was sent while the installer ran.'
    Assert ((Get-InstalledVersion) -eq $VersionB) "The installed version is $(Get-InstalledVersion), not $VersionB."
    Done

    Step 'U7 the new version runs and everything the user had is kept'
    $newTray = Wait-Until { @(Get-InstalledTray | Where-Object { $_.Id -ne $tray.Id }) } 120 'the tray to restart'
    Assert ($null -eq (Get-Process -Id $tray.Id -ErrorAction SilentlyContinue)) 'The old tray still runs.'
    $state = Wait-Until { $s = Get-UpdateState; if ($s -and $s.current -eq $VersionB -and $s.status -eq 'idle') { $s } } 120 'the new tray to report the new version'
    Assert ([bool](Select-String -LiteralPath (Join-Path $data 'logs\setup.log') -SimpleMatch 'was not confirmed online' -Quiet)) 'The setup log does not say that the new version was not confirmed online.'
    Assert ($null -eq $state.available -and $null -eq $state.error) 'state.json still shows an update or an error.'
    # The new tray first finds the old installer still held by the setup that started it, and removes it on a later tick.
    Wait-Until { (@(Get-ChildItem -LiteralPath $updateDir -Filter 'BubblePlay-Setup-*').Count -eq 0) -and -not (Test-Path -LiteralPath (Join-Path $updateDir 'manifest.json')) } 60 'the downloaded installer and manifest to be removed' | Out-Null
    $entry = Get-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BubblePlay' -ErrorAction SilentlyContinue
    Assert ($null -ne $entry -and $entry.DisplayVersion -eq $VersionB) 'Apps & Features does not show the new version.'
    Assert ((Get-FileHash (Join-Path $data 'host.json')).Hash -eq $configHash) 'The update rewrote host.json.'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'device-key.bin')) -eq 'synthetic key material') 'The device key changed.'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'pairings.json')) -eq '{"synthetic":true}') 'Pairings changed.'
    $runAfter = Get-ItemProperty -Path $runKey -Name BubblePlayTray -ErrorAction SilentlyContinue
    Assert ($null -ne $runAfter -and $runAfter.BubblePlayTray -eq $runBefore.BubblePlayTray) 'Autostart is not as it was before the update.'
    Done

    Step 'U8 uninstall'
    Get-InstalledTray | Stop-Process -Force
    Assert ((Start-Process -FilePath (Join-Path $setupDir 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/REMOVEDATA' -Wait -PassThru).ExitCode -eq 0) 'Uninstall failed.'
    Assert (-not (Test-Path -LiteralPath $bp)) 'Program Files\BubblePlay is still there.'
    Done
    Write-Host 'The update scenarios passed.'
}
catch {
    Show-Diagnostics
    throw
}
finally {
    if ($server) { Stop-Job $server -ErrorAction SilentlyContinue; Remove-Job $server -Force -ErrorAction SilentlyContinue }
}
exit 0
