# The delay with the media sealed and not sealed, on one machine in one run: how long a change on the PC's screen takes to show in
# the viewer's picture.
#
# What it measures: tools/flash-window.ps1 fills the PC's screen with one flat colour and changes it every 400 ms, logging the
# moment (QueryPerformanceCounter ticks; one clock for every process of the machine) right after it painted. This script reads the
# viewer window's own pixels as fast as it can (the centre of the picture) and, for each change, takes the first reading that shows
# the new colour. So the figure is the whole way: paint on the PC, screen capture, encode, send (sealed or not), relay, receive, open,
# decode, render in the viewer window, and this script's reading (a reading takes some tens of milliseconds, so the resolution is about
# that, and a few milliseconds of the desktop compositor are in it too). The same code runs in both modes; only the host differs:
# the first host of the run announces media-aead-v1 (the sealed session), the second one is built from the same source with that
# announcement switched off (e2e-host-plain), so the same viewer gets unsealed media. Rounds alternate (sealed, plain, sealed, plain).
# It is a measurement, not a pass/fail case: it fails only when too few changes were seen to give a figure.
. "$PSScriptRoot/e2ee.ps1"   # the tap helpers, Restart-Viewer; session.ps1 and pairing.ps1 come with it

function Measure-Delay([string]$Mode, [int]$Flips = 60) {
  Use-App 'viewer'
  $appPid = Get-ViewerPid
  $ready = Join-Path $RunDir "flash-$Mode.ready"
  $log = Join-Path $RunDir "flash-$Mode.log"
  Remove-Item $ready, $log, "$log.done" -ErrorAction SilentlyContinue
  $null = Start-Tracked "flash-$Mode" (Get-Process -Id $PID).Path @('-NoProfile', '-File', (Join-Path $PSScriptRoot '..\tools\flash-window.ps1'), $ready, $log, "$Flips", '400') @{} $LogDir $RunDir
  $null = Wait-Until { Test-Path $ready } 30 'the flash window is shown'
  $palette = @(@(230, 30, 30), @(30, 200, 30), @(30, 30, 230), @(230, 220, 30))
  $samples = New-Object System.Collections.Generic.List[object]
  $limit = [Diagnostics.Stopwatch]::StartNew()
  while (-not (Test-Path "$log.done") -and $limit.Elapsed.TotalSeconds -lt ($Flips * 0.4 + 30)) {
    $bmp = Get-AppPicture $appPid
    $t = [Diagnostics.Stopwatch]::GetTimestamp()
    $x = [int]($bmp.Width / 2); $y = [int]($bmp.Height / 2)
    $r = 0; $g = 0; $b = 0; $n = 0
    for ($dy = -4; $dy -le 4; $dy += 2) { for ($dx = -4; $dx -le 4; $dx += 2) { $p = $bmp.GetPixel($x + $dx, $y + $dy); $r += $p.R; $g += $p.G; $b += $p.B; $n++ } }
    $bmp.Dispose()
    $r /= $n; $g /= $n; $b /= $n
    $best = -1; $bestD = 1e9
    for ($i = 0; $i -lt 4; $i++) { $d = [Math]::Pow($r - $palette[$i][0], 2) + [Math]::Pow($g - $palette[$i][1], 2) + [Math]::Pow($b - $palette[$i][2], 2); if ($d -lt $bestD) { $bestD = $d; $best = $i } }
    # Only a reading close to a palette colour counts (the picture is lossy; black or a half-way blend is "unknown").
    $samples.Add([pscustomobject]@{ T = $t; C = $(if ($bestD -lt 3000) { $best } else { -1 }) })
  }
  $null = Wait-Until { Test-Path "$log.done" } 30 'the flash window ends'
  Stop-Tracked "flash-$Mode"
  $freq = [double][Diagnostics.Stopwatch]::Frequency
  $lat = @()
  foreach ($line in Get-Content $log) {
    $f = $line -split ' '
    $c = [int]$f[1]; $t0 = [long]$f[2]
    $hit = $samples | Where-Object { $_.T -ge $t0 -and $_.C -eq $c } | Select-Object -First 1
    # A reading that already showed the colour before the paint was logged cannot count (the previous colour differs, so it does not occur).
    if ($hit -and (($hit.T - $t0) / $freq) -lt 3) { $lat += (($hit.T - $t0) / $freq * 1000) }
  }
  $per = if ($samples.Count) { [Math]::Round($limit.Elapsed.TotalSeconds * 1000 / $samples.Count, 1) } else { 0 }
  Write-Info "delay $Mode : $($lat.Count) of $Flips changes seen, $($samples.Count) readings (one per $per ms)"
  [pscustomobject]@{ Mode = $Mode; Latencies = $lat; Readings = $samples.Count; ReadMs = $per }
}

function Get-Percentile([double[]]$Values, [double]$P) {
  $v = @($Values | Sort-Object)
  if ($v.Count -eq 0) { return $null }
  $v[[Math]::Min($v.Count - 1, [int][Math]::Floor($P * ($v.Count - 1) + 0.5))]
}

function Invoke-Suite-latency {
  $script:Desktop = Set-DesktopSize 1920 1080
  $null = Start-E2EApp $Kit $RunDir $LogDir 'host-ui'
  $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost
  foreach ($a in 'host-ui', 'viewer') { Use-App $a; Run-J 'first-run' }
  $null = Pair-ByHand
  $results = @{ sealed = @(); plain = @() }
  Invoke-Test 'the delay, sealed and not sealed, in alternating rounds (a measurement; fails only when too few changes were seen)' {
    foreach ($mode in 'sealed', 'plain', 'sealed', 'plain') {
      $want = if ($mode -eq 'sealed') { 'e2e-host' } else { 'e2e-host-plain' }
      if ($script:HostKit -ne $want) {
        Stop-Tracked 'host'
        $script:HostKit = $want
        $null = Start-E2EHost $Kit $RunDir $LogDir $Relay -Identity $HostInfo
        $null = Wait-Until { Test-RelayPresence $Relay $HostInfo.PcId } 60 'the relay reports the PC online again'
      }
      Restart-Viewer
      Connect-Session
      $state = if ($mode -eq 'sealed') { 'media sealed end to end for this session' } else { 'media not sealed for this session' }
      $null = Wait-Until { @(Get-ViewerLogLines $state).Count -ge 1 } 30 "the viewer logs '$state'"
      $m = Measure-Delay $mode
      $results[$mode] += $m.Latencies
      Leave-Session
    }
    $lines = foreach ($mode in 'sealed', 'plain') {
      $v = [double[]]$results[$mode]
      "{0}: frames {1}, p50 {2:N0} ms, p95 {3:N0} ms, min {4:N0} ms, max {5:N0} ms" -f $mode, $v.Count, (Get-Percentile $v 0.5), (Get-Percentile $v 0.95), (($v | Measure-Object -Minimum).Minimum), (($v | Measure-Object -Maximum).Maximum)
    }
    $lines | ForEach-Object { Write-Info "DELAY $_" }
    [IO.File]::WriteAllLines((Join-Path $Out 'delay.txt'), $lines)
    [IO.File]::WriteAllText((Join-Path $Out 'delay.json'), (@{ sealed = $results.sealed; plain = $results.plain } | ConvertTo-Json -Compress))
    Assert-True ($results.sealed.Count -ge 40) "changes seen with the media sealed ($($results.sealed.Count) of 120)"
    Assert-True ($results.plain.Count -ge 40) "changes seen with the media not sealed ($($results.plain.Count) of 120)"
  }
}
