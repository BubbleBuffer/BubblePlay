<#
End-to-end tests on one Windows machine: our own relay on 127.0.0.1, the real host and the real Flutter app.
  ./e2e/run.ps1 -Kit <dir> [-Suite pairing|session|all] [-Out <dir>]
<dir> holds e2e-relay, e2e-host and e2e-app, as the E2E workflow builds them (docs: e2e/README.md).
Only for a GitHub runner or a test machine (E2E_TEST_MACHINE=1); it refuses to run next to an installed BubblePlay.
-RealPc is for a person's PC with BubblePlay installed and running (night run, e2e/night/start.ps1, which also puts everything back):
it changes no display setting, shows a pattern over the desktop, takes screenshots of the test app's window only, runs only the
session cases listed in e2e/README.md, and stops at once when a person uses the PC.
#>
param(
  [Parameter(Mandatory)][string]$Kit,
  [string]$Suite = 'all',
  [string]$Out = (Join-Path $PWD 'e2e-out'),
  [switch]$RealPc,
  [int]$Passes = 1,
  # compat: oldhost (this app against the alpha.4 host) or oldapp (the alpha.4 app against this host); see suites/compat.ps1
  # web: sealed, oldhost (this web viewer against the alpha.4 host) or oldviewer (the alpha.4 web viewer against this host); see suites/web.ps1
  [string]$Variant = '',
  [double]$IdleMinutes = 10,
  [string]$InstalledPipeSuffix = '',
  [string]$PidFile = '',
  [string]$AbortFile = '',
  [string]$RunBase = ''
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
. "$here/lib/common.ps1"
. "$here/lib/guard.ps1"
. "$here/lib/relay.ps1"
. "$here/lib/host.ps1"
. "$here/lib/pipe.ps1"
. "$here/lib/app.ps1"
. "$here/lib/input.ps1"
. "$here/lib/picture.ps1"
. "$here/lib/display.ps1"
. "$here/lib/ui.ps1"
. "$here/lib/tests.ps1"

$script:RealPc = [bool]$RealPc
$script:Aborted = $null
$script:Passes = $Passes
$script:PassNo = 0
$script:QualitySet = $false
if ($Variant -eq 'oldhost') { $script:HostKit = 'e2e-host-old' }
if ($Variant -eq 'oldapp') { $script:AppKit = 'e2e-app-old' }
if ($Variant -in 'oldviewer', 'oldboth') { $script:RelayAssets = 'e2e-viewer-old' }
if ($Variant -eq 'oldboth') { $script:HostKit = 'e2e-host-old' }   # diagnostic: the alpha.4 viewer against the alpha.4 host
$script:Variant = $Variant
if ($PidFile) { $script:PidList = $PidFile }
$Kit = (Resolve-Path $Kit).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$LogDir = Join-Path $Out 'logs'
$base = if ($RunBase) { $RunBase } elseif ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$RunDir = Join-Path $base ("bp-e2e-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force $RunDir | Out-Null

Write-Step 'Preflight'
if (-not $RealPc) { Assert-TestMachine }
$suites = if ($Suite -eq 'all') { @('session', 'pairing' | Where-Object { Test-Path (Join-Path $here "suites/$_.ps1") }) } else { @($Suite) }

try {
  if ($RealPc) {
    # A person's PC: an installed BubblePlay is expected; the run stops unless nobody is using the PC (no input for
    # $IdleMinutes minutes, no viewer connected to the installed host).
    Write-Info "run folder: $RunDir"
    $script:SessionSuffix = $InstalledPipeSuffix
    Start-Guard $IdleMinutes { Get-RemoteSessionReason $script:SessionSuffix } $AbortFile
  }
  Write-Step 'Relay'
  $Relay = Start-E2ERelay $Kit $RunDir $LogDir -Tap:($suites -contains 'e2ee' -or $suites -contains 'compat' -or $suites -contains 'latency' -or $suites -contains 'web')
  Write-Step 'Host'
  # A short pairing window (test hook of the host) lets the expired-code test finish in a minute.
  $HostInfo = Start-E2EHost $Kit $RunDir $LogDir $Relay -PairWindowSeconds 60 -Audio:($suites -contains 'e2ee' -or $suites -contains 'compat' -or $suites -contains 'web')
  Write-Step 'Host is serving and the relay knows it'
  $Pipe = Open-DevicesPipe
  $hello = $null
  $null = Wait-Until { $Pipe.Pump(300); $script:hello = $Pipe.Last('hello'); $script:hello } 60 'the host says hello on its Devices pipe'
  Assert-IsolationLive $RunDir
  Write-Info "host hello: pcName=$($hello.pcName) pcId=$($hello.pcId) relayOnline=$($hello.relayOnline)"
  $null = Wait-Until { $Pipe.Pump(300); $r = $Pipe.Last('relay'); ($r -and $r.online) -or ($Pipe.Last('hello').relayOnline) } 60 'the host is online at the relay'
  $null = Wait-Until { Test-RelayPresence $Relay $HostInfo.PcId } 30 'the relay reports the PC online'
  foreach ($s in $suites) {
    . "$here/suites/$s.ps1"
    & "Invoke-Suite-$s"
  }
}
catch {
  if ("$_" -like '*E2E-ABORT:*') { $script:Aborted = ("$_" -replace '^.*E2E-ABORT:\s*', ''); Write-Host "ABORTED: $script:Aborted"; $script:Failures += "aborted: $script:Aborted" }
  else {
  Write-Host "FATAL: $_"
  Write-Host $_.ScriptStackTrace
  $script:Failures += "setup: $_"
  }
}
finally {
  try { if ($script:BbInfo -and (Test-Path $script:BbInfo)) { Save-AppState 'final' $Out } } catch { }
  try { if (-not $script:Aborted) { Save-Screen (Join-Path $Out 'state\final-screen.png') } } catch { }
  Stop-Guard
  Stop-AllTracked
  Get-ChildItem $RunDir -Recurse -Filter *.jsonl -ErrorAction SilentlyContinue | ForEach-Object {
    $rel = $_.FullName.Substring($RunDir.Length).TrimStart('\') -replace '[\\:]', '_'
    Copy-Item $_.FullName (Join-Path $LogDir $rel) -ErrorAction SilentlyContinue
  }
  Write-Results $Out
  [IO.File]::WriteAllLines((Join-Path $Out 'secrets.txt'), $script:Secrets)
}
if ($script:Aborted) { Write-Host "E2E ABORTED: $script:Aborted"; exit 3 }
if ($script:Failures.Count -gt 0) { Write-Host "E2E FAILED: $($script:Failures.Count) failure(s)"; exit 1 }
Write-Host 'E2E passed'
