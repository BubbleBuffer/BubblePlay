<#
The night run: the session cases of the end-to-end tests on a real PC with a GPU, next to an installed, running BubblePlay, from the
builds the E2E workflow made (no builds here). One command:

  pwsh -NoProfile -File e2e/night/start.ps1                (downloads the kit of the latest green master run first)
  pwsh -NoProfile -File e2e/night/start.ps1 -Kit <dir>     (a kit made by e2e/night/get-kit.ps1)

It starts only when nobody uses the PC: no keyboard or mouse input for -IdleMinutes (10) and no viewer connected to the installed
host. While it runs it stops at once when a person moves the mouse or types or a remote session begins. It never changes the
desktop size, monitors, power, audio or firewall settings. Its real mouse and keyboard input goes only to the test app's window;
the host side of the test goes to a file. Hard limit -LimitMinutes (15). Whatever happens it then ends every process it started
(by id), puts the mouse and the foreground window back (unless a person is using the PC), deletes the test keys and the run's
working folder, and writes result.json and summary.txt into the out folder (nothing is uploaded).

Exit codes: 0 all cases passed, 1 a case failed, 2 refused to start, 3 aborted (a person or a remote session), 4 time limit,
5 ran, but a case could not show what it checks (for example the host could not crop): not a pass.
#>
param(
  [string]$Kit = '',
  [string]$Run = '',
  [string]$Out = '',
  [double]$IdleMinutes = 10,
  [double]$LimitMinutes = 15,
  [int]$Passes = 5,
  [string]$InstalledPipeSuffix = ''
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
. "$here/../lib/common.ps1"
. "$here/../lib/guard.ps1"

$started = Get-Date
if (-not $Out) { $Out = Join-Path $PWD ('night-out\' + $started.ToString('yyyyMMdd-HHmmss')) }
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$runOut = Join-Path $Out 'run'
$runBase = Join-Path $Out 'work'        # the run's working folder: deleted at the end
$pidFile = Join-Path $Out 'pids.txt'
$script:PidFile = $pidFile
$abortFile = Join-Path $Out 'abort.txt'
$logFile = Join-Path $Out 'launcher.log'
function Log([string]$Text) { $line = "[{0:HH:mm:ss}] {1}" -f (Get-Date), $Text; Write-Host $line; Add-Content -Path $logFile -Value $line }

$res = [ordered]@{ status = 'refused'; reason = $null; exitCode = 2; started = $started.ToString('o'); ended = $null; seconds = 0
  limitMinutes = $LimitMinutes; idleMinutes = $IdleMinutes; passes = $Passes; kit = $null; tests = @(); cleanup = [ordered]@{} }
$child = $null
$personUsing = $false
$cursor0 = $null; $front0 = 0

function Write-Result {
  $res.ended = (Get-Date).ToString('o'); $res.seconds = [int]((Get-Date) - $started).TotalSeconds
  $res | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $Out 'result.json')
  $t = [System.Collections.Generic.List[string]]::new()
  $t.Add("Night run: $($res.status)" + $(if ($res.reason) { " - $($res.reason)" } else { '' }))
  $t.Add("Started $($res.started), $($res.seconds) s, limit $LimitMinutes min, $Passes pass(es) of the zoom case")
  foreach ($x in $res.tests) { $t.Add(("  {0,-6} {1}{2}" -f $x.result, $x.name, $(if ($x.error) { " : $($x.error)" } else { '' }))) }
  $t.Add('Clean-up: ' + (($res.cleanup.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ', '))
  $t | Set-Content (Join-Path $Out 'summary.txt')
  $t | ForEach-Object { Write-Host $_ }
}

try {
  # --- the kit
  if (-not $Kit) {
    $Kit = Join-Path $Out 'kit'
    Log 'downloading the kit of the latest green master run'
    & "$here/get-kit.ps1" -Dest $Kit -Run $Run
    if ($LASTEXITCODE -ne 0) { throw 'could not download the kit' }
  }
  $Kit = (Resolve-Path $Kit).Path
  $res.kit = $Kit
  foreach ($f in 'e2e-relay\bp-relay.exe', 'e2e-host\bubbleplay-host.exe', 'e2e-app\tools\bb.exe') { if (-not (Test-Path (Join-Path $Kit $f))) { throw "the kit lacks $f" } }
  if (-not (Get-Command node -ErrorAction SilentlyContinue)) { throw 'node is not on PATH (the run needs it to make the test host key)' }

  # --- nobody may be using the PC (the same checks run again inside the run before every step that takes focus)
  $idle = [E2eGuard]::IdleMs() / 60000.0
  if ($idle -lt $IdleMinutes) { $res.reason = ("the PC was used {0:N1} minutes ago; the run starts after {1} minutes without input" -f $idle, $IdleMinutes); Log "REFUSED: $($res.reason)"; throw 'E2E-REFUSED' }
  $why = Get-RemoteSessionReason $InstalledPipeSuffix
  if ($why) { $res.reason = $why; Log "REFUSED: $why"; throw 'E2E-REFUSED' }

  # --- what to put back
  $cursor0 = [E2eGuard]::Cursor(); $front0 = [E2eGuard]::Foreground()
  Log ("mouse at {0},{1}; foreground window {2}" -f $cursor0[0], $cursor0[1], $front0)

  # --- the run, in its own process
  $pwsh = (Get-Process -Id $PID).Path
  $argv = @('-NoProfile', '-File', (Join-Path $here '..\run.ps1'), '-Kit', $Kit, '-Suite', 'session', '-Out', $runOut, '-RealPc',
    '-Passes', "$Passes", '-IdleMinutes', "$IdleMinutes", '-InstalledPipeSuffix', $InstalledPipeSuffix, '-PidFile', $pidFile, '-AbortFile', $abortFile, '-RunBase', $runBase)
  $child = Start-Process -FilePath $pwsh -ArgumentList @($argv | ForEach-Object { '"' + $_ + '"' }) -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $Out 'run.out.log') -RedirectStandardError (Join-Path $Out 'run.err.log')
  Add-Content $pidFile "run $($child.Id) $($child.StartTime.ToFileTimeUtc())"
  Log "the run started (pid $($child.Id)), limit $LimitMinutes minutes"
  $res.status = 'running'

  $deadline = (Get-Date).AddMinutes($LimitMinutes)
  $lastSession = Get-Date
  $ended = $null
  while (-not $child.HasExited) {
    Start-Sleep -Milliseconds 300
    if ((Get-Date) -ge $deadline) { $ended = 'timeout'; break }
    if (((Get-Date) - $lastSession).TotalSeconds -ge 2) {
      $lastSession = Get-Date
      $why = Get-RemoteSessionReason $InstalledPipeSuffix
      if ($why) { $ended = 'session'; $res.reason = $why; break }
    }
  }
  if ($ended -eq 'timeout') { $res.status = 'timeout'; $res.exitCode = 4; $res.reason = "the time limit of $LimitMinutes minutes was reached"; Log $res.reason }
  elseif ($ended -eq 'session') { $res.status = 'aborted'; $res.exitCode = 3; Log "ABORT: $($res.reason)" }
  else {
    $child.WaitForExit()
    if (Test-Path $abortFile) {
      $res.status = 'aborted'; $res.exitCode = 3; $res.reason = (Get-Content $abortFile -Raw).Trim(); $personUsing = $true; Log "ABORT: $($res.reason)"
    } elseif ($child.ExitCode -eq 3) {
      $res.status = 'aborted'; $res.exitCode = 3; $res.reason = 'the run stopped itself (see run.out.log)'
      $m = Select-String -Path (Join-Path $Out 'run.out.log') -Pattern 'E2E ABORTED: (.*)' | Select-Object -Last 1
      if ($m) { $res.reason = $m.Matches[0].Groups[1].Value.Trim(); if ($res.reason -match 'person') { $personUsing = $true } }
      Log "ABORT: $($res.reason)"
    } else {
      $res.status = 'finished'
    }
  }
}
catch {
  if ("$_" -ne 'E2E-REFUSED') {
    $res.status = 'failed'; $res.exitCode = 1; $res.reason = "launcher error: $_"
    Log "ERROR: $_"
  }
}
finally {
  # --- clean-up, always
  $cl = $res.cleanup
  # 1. everything the run started, by id (and start time, so a reused id is never touched), children included
  $killed = 0; $left = 0
  if ($child -and -not $child.HasExited) { & taskkill.exe /PID $child.Id /T /F 2>&1 | Out-Null; $null = $child.WaitForExit(5000) }
  if (Test-Path $pidFile) {
    foreach ($line in Get-Content $pidFile) {
      $f = $line -split ' '
      if ($f.Count -lt 3) { continue }
      $p = Get-Process -Id ([int]$f[1]) -ErrorAction SilentlyContinue
      if ($p -and ($f[2] -eq '0' -or $p.StartTime.ToFileTimeUtc().ToString() -eq $f[2])) {
        & taskkill.exe /PID $p.Id /T /F 2>&1 | Out-Null; $null = $p.WaitForExit(5000); $killed++
        if (Get-Process -Id $p.Id -ErrorAction SilentlyContinue) { $left++ }
      }
    }
  }
  $cl.processesEnded = $killed; $cl.processesLeft = $left
  # 2. the mouse and the foreground window back, unless a person is using the PC now
  if ($cursor0) {
    Start-Sleep -Milliseconds 1500
    if ($personUsing) { $cl.mouseAndWindow = 'left alone: a person is using the PC' }
    else {
      [E2eGuard]::SetCursor($cursor0[0], $cursor0[1]); $null = [E2eGuard]::RestoreForeground($front0)
      Start-Sleep -Milliseconds 300
      $now = [E2eGuard]::Cursor()
      $cl.mouseAndWindow = if ([Math]::Abs($now[0] - $cursor0[0]) -le 1 -and [Math]::Abs($now[1] - $cursor0[1]) -le 1 -and [E2eGuard]::Foreground() -eq $front0) { 'put back' } else { 'put back, but a position or window differs' }
    }
  }
  # 3. the test keys and tokens: redact what stays in the out folder, delete the secrets list and the working folder
  try { if (Test-Path (Join-Path $runOut 'secrets.txt')) { & "$here/../lib/redact.ps1" -Dir $runOut | Out-Null } } catch { }
  Remove-Item (Join-Path $runOut 'secrets.txt') -Force -ErrorAction SilentlyContinue
  if ((Test-Path $runBase) -and (Split-Path $runBase -Leaf) -eq 'work') {
    # The folder holds only what the run made: no junctions or links are made there. Look before deleting anyway.
    $links = @(Get-ChildItem $runBase -Recurse -Force -Attributes ReparsePoint -ErrorAction SilentlyContinue)
    if ($links.Count -eq 0) { Remove-Item $runBase -Recurse -Force -ErrorAction SilentlyContinue }
  }
  $cl.workFolder = if (Test-Path $runBase) { 'still there' } else { 'deleted' }
  $cl.secretsFile = if (Test-Path (Join-Path $runOut 'secrets.txt')) { 'still there' } else { 'deleted' }
  # 4. the answer
  try {
    $rj = Join-Path $runOut 'results.json'
    if (Test-Path $rj) {
      $r = Get-Content $rj -Raw | ConvertFrom-Json
      $res.tests = @($r.results | ForEach-Object {
          $state = if ($_.passed) { 'PASS' } elseif ($_.PSObject.Properties['skipped']) { 'SKIP' } elseif ($_.PSObject.Properties['aborted']) { 'ABORT' } else { 'FAIL' }
          [ordered]@{ name = $_.name; result = $state; error = $_.error } })
      if ($res.status -eq 'finished') {
        if (@($r.failures).Count -gt 0 -or $child.ExitCode -ne 0) { $res.status = 'failed'; $res.exitCode = 1; $res.reason = (@($r.failures) -join ' | ') }
        elseif (@($res.tests | Where-Object { $_.result -eq 'SKIP' }).Count -gt 0) { $res.status = 'not-proven'; $res.exitCode = 5; $res.reason = 'a case ended as skipped: ' + (($res.tests | Where-Object { $_.result -eq 'SKIP' } | Select-Object -First 1).error) }
        else { $res.status = 'passed'; $res.exitCode = 0 }
      }
    } elseif ($res.status -eq 'finished') { $res.status = 'failed'; $res.exitCode = 1; $res.reason = 'the run wrote no results (see run.err.log)' }
  } catch { Log "could not read the results: $_" }
  Write-Result
}
exit $res.exitCode
