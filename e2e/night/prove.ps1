<#
Proves the safety paths of the night run (e2e/night/start.ps1) on a GitHub runner, never on a person's PC: it runs the launcher
with the test host as "the installed host" and plays the person itself.
  - an unattended run is refused when the PC was used a moment ago (nothing is started);
  - a full run with the guard on: no false stop from its own input, its clicks land, the mouse and the window are put back;
  - a missing isolation setting stops the run before any app starts;
  - a mouse move and a key press by "a person" stop the run within seconds, everything is ended, the mouse is left alone;
  - a viewer connecting stops the run, everything is ended, the mouse and the foreground window are put back;
  - the time limit ends the run and puts everything back;
  - after every run: no process of the run is left, its working folder and the secrets list are gone, result.json and summary.txt exist.
Run by the E2E workflow (manual run with night=true). Exit 1 when a check fails.
#>
param([Parameter(Mandatory)][string]$Kit, [Parameter(Mandatory)][string]$Out)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
. "$here/../lib/common.ps1"
. "$here/../lib/guard.ps1"
. "$here/../lib/input.ps1"
$Kit = (Resolve-Path $Kit).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$script:Bad = [System.Collections.Generic.List[string]]::new()
$script:Report = [System.Collections.Generic.List[string]]::new()

function Check([bool]$Ok, [string]$What) {
  $line = $(if ($Ok) { 'ok   ' } else { 'FAIL ' }) + $What
  Write-Host $line; $script:Report.Add($line)
  if (-not $Ok) { $script:Bad.Add($What) }
}

# A window of our own in front and the pointer at a known place, so "put back" can be checked.
function Set-Fixture {
  $p = Start-Process notepad.exe -PassThru
  Start-Sleep -Seconds 2
  $null = [E2eInput]::Focus([uint32]$p.Id)
  [E2eGuard]::SetCursor(320, 240)
  Start-Sleep -Milliseconds 500
  $script:Fixture = [pscustomobject]@{ Pid = $p.Id; Cursor = [E2eGuard]::Cursor(); Front = [E2eGuard]::Foreground() }
}
function Remove-Fixture { try { Stop-Process -Id $script:Fixture.Pid -Force -ErrorAction SilentlyContinue } catch { } }

function Start-Night([string]$Name, [string[]]$ArgList = @(), [hashtable]$EnvVars = @{}) {
  $o = Join-Path $Out $Name
  $pwsh = (Get-Process -Id $PID).Path
  $a = @('-NoProfile', '-File', (Join-Path $here 'start.ps1'), '-Kit', $Kit, '-Out', $o) + $ArgList
  foreach ($k in $EnvVars.Keys) { [Environment]::SetEnvironmentVariable($k, $EnvVars[$k], 'Process') }
  try { $p = Start-Process $pwsh -ArgumentList @($a | ForEach-Object { '"' + $_ + '"' }) -PassThru -WindowStyle Hidden -RedirectStandardOutput "$o.out.log" -RedirectStandardError "$o.err.log" }
  finally { foreach ($k in $EnvVars.Keys) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } }
  [pscustomobject]@{ Name = $Name; Out = $o; Proc = $p; Started = Get-Date }
}
function Wait-Night($N, [int]$TimeoutSec = 480) {
  if (-not $N.Proc.WaitForExit($TimeoutSec * 1000)) { & taskkill.exe /PID $N.Proc.Id /T /F | Out-Null; Check $false "$($N.Name): the launcher ended in time" }
  $N.Proc.ExitCode
}
function Wait-Trigger($N, [string]$Pattern, [int]$TimeoutSec = 240) {
  $log = Join-Path $N.Out 'run.out.log'
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while ($sw.Elapsed.TotalSeconds -lt $TimeoutSec) {
    if ((Test-Path $log) -and (Select-String -Path $log -Pattern $Pattern -Quiet)) { return $true }
    if ($N.Proc.HasExited) { return $false }
    Start-Sleep -Milliseconds 100
  }
  $false
}
function Get-NightResult($N) { $f = Join-Path $N.Out 'result.json'; if (Test-Path $f) { Get-Content $f -Raw | ConvertFrom-Json } else { $null } }

# What every run must leave behind, however it ended.
function Assert-CleanedUp($N, [bool]$MouseBack) {
  $o = $N.Out
  Check ((Test-Path (Join-Path $o 'result.json')) -and (Test-Path (Join-Path $o 'summary.txt'))) "$($N.Name): result.json and summary.txt are written"
  $pids = Join-Path $o 'pids.txt'
  $alive = @()
  if (Test-Path $pids) {
    foreach ($line in Get-Content $pids) {
      $f = $line -split ' '
      if ($f.Count -lt 3) { continue }
      $p = Get-Process -Id ([int]$f[1]) -ErrorAction SilentlyContinue
      if ($p -and ($f[2] -eq '0' -or $p.StartTime.ToFileTimeUtc().ToString() -eq $f[2])) { $alive += "$($f[0]) $($f[1])" }
    }
  }
  Check ($alive.Count -eq 0) "$($N.Name): no process of the run is left ($($alive -join ', '))"
  Check (-not (Test-Path (Join-Path $o 'work'))) "$($N.Name): the working folder (keys, tokens, host data) is deleted"
  Check (-not (Test-Path (Join-Path $o 'run\secrets.txt'))) "$($N.Name): the secrets list is deleted"
  Check (-not (Get-ChildItem $o -Recurse -Filter relay.json -ErrorAction SilentlyContinue)) "$($N.Name): no relay token file is left"
  if ($MouseBack) {
    $c = [E2eGuard]::Cursor()
    Check ([Math]::Abs($c[0] - $script:Fixture.Cursor[0]) -le 1 -and [Math]::Abs($c[1] - $script:Fixture.Cursor[1]) -le 1) "$($N.Name): the mouse is back where it was ($($c -join ','), was $($script:Fixture.Cursor -join ','))"
    Check ([E2eGuard]::Foreground() -eq $script:Fixture.Front) "$($N.Name): the foreground window is back"
  }
}

# --- 1. the isolation settings are checked before any app starts
Set-Fixture
$n = Start-Night 'isolation' @('-IdleMinutes', '0', '-Passes', '1') @{ E2E_LEAVE_OUT = 'BUBBLEPLAY_TEST_PIPE_SUFFIX' }
$code = Wait-Night $n 180
$r = Get-NightResult $n
Check ($code -eq 3 -and $r -and $r.status -eq 'aborted' -and $r.reason -match 'isolation') "isolation: a missing setting stops the run (exit $code, $($r.status): $($r.reason))"
Check (-not (Select-String -Path (Join-Path $n.Out 'run.out.log') -Pattern 'started (viewer|host-ui)' -Quiet)) 'isolation: no app was started'
Assert-CleanedUp $n $true
Remove-Fixture

# --- 2. a PC used a moment ago is refused, nothing is started
Set-Fixture
[E2eInput]::Key(0x88)
$n = Start-Night 'busy' @('-IdleMinutes', '3')
$code = Wait-Night $n 120
$r = Get-NightResult $n
Check ($code -eq 2 -and $r -and $r.status -eq 'refused') "busy: the run is refused after recent input (exit $code, $($r.status): $($r.reason))"
Check (-not (Test-Path (Join-Path $n.Out 'pids.txt'))) 'busy: nothing was started'
Remove-Fixture

# --- 3. a full run with the guard on: its own input never stops it, its clicks land, everything is put back
Set-Fixture
$n = Start-Night 'full' @('-IdleMinutes', '0', '-Passes', '1')
$code = Wait-Night $n 840
$r = Get-NightResult $n
Check ($r -ne $null) 'full: the run wrote its result'
if ($r) {
  Check ($r.status -in 'passed', 'not-proven') "full: no false stop and no failure (exit $code, $($r.status): $($r.reason))"
  foreach ($t in $r.tests) { Write-Host ("  {0,-6} {1} {2}" -f $t.result, $t.name, $t.error) }
  foreach ($want in 'connect:', 'real keys arrive', 'a click lands') { Check (@($r.tests | Where-Object { $_.name -like "$want*" -and $_.result -eq 'PASS' }).Count -eq 1) "full: '$want' passed with real input on the test app's window" }
  Check (@($r.tests | Where-Object { $_.result -eq 'ABORT' -or $_.result -eq 'FAIL' }).Count -eq 0) 'full: no case failed or was aborted'
}
Assert-CleanedUp $n $true
Remove-Fixture

# --- 4. a person moves the mouse
Set-Fixture
$person = @(-1, -1)
$n = Start-Night 'person-mouse' @('-IdleMinutes', '0', '-Passes', '1')
if (Wait-Trigger $n 'started viewer') {
  $moved = Get-Date; [E2eGuard]::SetCursor(611, 377); $person = [E2eGuard]::Cursor()
  $abortFile = Join-Path $n.Out 'abort.txt'
  $sw = [Diagnostics.Stopwatch]::StartNew(); while (-not (Test-Path $abortFile) -and $sw.Elapsed.TotalSeconds -lt 10) { Start-Sleep -Milliseconds 50 }
  Check (Test-Path $abortFile) ("person-mouse: the run noticed within {0:N1} s" -f ((Get-Date) - $moved).TotalSeconds)
  Check (((Get-Date) - $moved).TotalSeconds -lt 3) 'person-mouse: it noticed within 3 seconds'
} else { Check $false 'person-mouse: the run reached the point where the apps start' }
$code = Wait-Night $n 120
$r = Get-NightResult $n
Check ($code -eq 3 -and $r -and $r.status -eq 'aborted' -and $r.reason -match 'person') "person-mouse: aborted for a person (exit $code, $($r.status): $($r.reason))"
Assert-CleanedUp $n $false
$c = [E2eGuard]::Cursor()
Check ($c[0] -eq $person[0] -and $c[1] -eq $person[1]) 'person-mouse: the person''s mouse position is left alone'
Remove-Fixture

# --- 5. a person types
Set-Fixture
$n = Start-Night 'person-key' @('-IdleMinutes', '0', '-Passes', '1')
if (Wait-Trigger $n 'TEST connect') {
  $typed = Get-Date; [E2eInput]::Key(0x88)
  $abortFile = Join-Path $n.Out 'abort.txt'
  $sw = [Diagnostics.Stopwatch]::StartNew(); while (-not (Test-Path $abortFile) -and $sw.Elapsed.TotalSeconds -lt 10) { Start-Sleep -Milliseconds 50 }
  Check (((Get-Date) - $typed).TotalSeconds -lt 3 -and (Test-Path $abortFile)) 'person-key: the run noticed a key within 3 seconds'
} else { Check $false 'person-key: the run reached the first case' }
$code = Wait-Night $n 120
$r = Get-NightResult $n
Check ($code -eq 3 -and $r -and $r.status -eq 'aborted' -and $r.reason -match 'person') "person-key: aborted for a person (exit $code, $($r.status): $($r.reason))"
Assert-CleanedUp $n $false
Remove-Fixture

# --- 6. a viewer connects to the "installed" host (here the test host stands in for it)
Set-Fixture
$n = Start-Night 'session' @('-IdleMinutes', '0', '-Passes', '1', '-InstalledPipeSuffix', 'e2ehost')
$code = Wait-Night $n 300
$r = Get-NightResult $n
Check ($code -eq 3 -and $r -and $r.status -eq 'aborted' -and $r.reason -match 'viewer is connected') "session: a connected viewer stops the run (exit $code, $($r.status): $($r.reason))"
Assert-CleanedUp $n $true
Remove-Fixture

# --- 7. the time limit
Set-Fixture
$n = Start-Night 'limit' @('-IdleMinutes', '0', '-Passes', '1', '-LimitMinutes', '0.6')
$code = Wait-Night $n 240
$r = Get-NightResult $n
Check ($code -eq 4 -and $r -and $r.status -eq 'timeout') "limit: the time limit ends the run (exit $code, $($r.status): $($r.reason))"
Check ($r -and $r.seconds -lt 90) "limit: and it ended soon after the limit ($($r.seconds) s)"
Assert-CleanedUp $n $true
Remove-Fixture

$script:Report | Set-Content (Join-Path $Out 'night-proof.txt')
if ($script:Bad.Count) { Write-Host "NIGHT PROOF FAILED: $($script:Bad.Count) check(s)"; exit 1 }
Write-Host 'NIGHT PROOF PASSED'
