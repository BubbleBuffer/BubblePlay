# Deliverable 2: a session with real input. The viewer app connects to the real host through our relay and the test
# drives the viewer window with real Windows input (SendInput: keys, clicks, wheel).
# The host and the viewer share one desktop, so the host's own SendInput would feed the viewer's capture again. The host
# (cargo feature test-input-sink, test builds only) therefore writes what it would inject to a file: $InputFile, one JSON
# line per key or mouse record. The tests read that file as ground truth for "what arrived on the PC". What this does not
# cover: the host's own SendInput call.

. "$PSScriptRoot/pairing.ps1"   # Pair-ByHand and its helpers

$script:InputFile = Join-Path $RunDir 'host-input.jsonl'
$MOUSE_MOVE = 0x1; $MOUSE_LEFTDOWN = 0x2; $MOUSE_LEFTUP = 0x4; $MOUSE_WHEEL = 0x800; $MOUSE_ABSOLUTE = 0x8000

# Everything the host recorded so far, as objects.
function Get-HostInput {
  if (-not (Test-Path $script:InputFile)) { return @() }
  $fs = [IO.File]::Open($script:InputFile, 'Open', 'Read', 'ReadWrite')
  try { $text = (New-Object IO.StreamReader($fs)).ReadToEnd() } finally { $fs.Dispose() }
  @($text -split "`n" | Where-Object { $_.Trim() } | ForEach-Object { $_ | ConvertFrom-Json })
}
function Get-HostInputCount { @(Get-HostInput).Count }
# The records after the first $Skip ones.
function Get-HostInputSince([int]$Skip) { @(Get-HostInput | Select-Object -Skip $Skip) }
function Get-KeyId($Record) { if ($Record.scan) { [int]$Record.scan } else { [int][E2eInput]::Scan([uint16]$Record.vk) } }

function Get-ViewerPid { $script:Apps['viewer'].Pid }

# The strip with Settings and Leave is hidden until the tab on the screen edge is tapped.
function Ensure-Strip {
  if (Test-BbId 'session-settings') { return }
  Tap-Id 'ToggleStripIntent'
  Wait-BbId 'session-settings' 10
}
function Click-Node([string]$Ident) {
  $n = Find-BbNode -Ident $Ident | Select-Object -First 1
  Assert-True $n "the screen has '$Ident'"
  Send-ClickPx (Get-ViewerPid) ($n.X + $n.W / 2) ($n.Y + $n.H / 2)
}

# Where a client-area point lands in the host's 0..65535 space: the picture is the host screen scaled to fit the area.
function Get-ExpectedHostPoint($Client, [double]$Fx, [double]$Fy) {
  Add-Type -AssemblyName System.Windows.Forms
  $b = [Windows.Forms.SystemInformation]::VirtualScreen
  $scale = [Math]::Min($Client.W / $b.Width, $Client.H / $b.Height)
  $pw = [Math]::Round($b.Width * $scale); $ph = [Math]::Round($b.Height * $scale)
  $px = [Math]::Floor(($Client.W - $pw) / 2); $py = [Math]::Floor(($Client.H - $ph) / 2)
  [pscustomobject]@{ ScreenW = $b.Width; ScreenH = $b.Height; X = [Math]::Min(1.0, [Math]::Max(0.0, ($Client.W * $Fx - $px) / $pw)); Y = [Math]::Min(1.0, [Math]::Max(0.0, ($Client.H * $Fy - $py) / $ph)) }
}

function Connect-Session {
  Use-App 'viewer'
  $connect = Get-BbNodes | Where-Object { $_.Ident -like 'home.pc.connect.*' } | Select-Object -First 1
  Assert-True $connect 'the PC row has a Connect button'
  Tap-Id $connect.Ident
  $null = Wait-Until { -not (Test-BbContains 'Waiting for video') -and (Test-BbContains 'Connected') } 60 'the session shows "Connected" and the picture is not "Waiting for video"'
  Save-Screen (Join-Path $Out 'state\session-connected.png')
}
function Leave-Session {
  Use-App 'viewer'
  Ensure-Strip
  Click-Node 'session-leave'
  Wait-BbContains 'Your PCs' 20
}

function Invoke-Suite-session {
  $null = Start-E2EApp $Kit $RunDir $LogDir 'host-ui'
  $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost
  foreach ($a in 'host-ui', 'viewer') { Use-App $a; Run-J 'first-run' }
  $null = Pair-ByHand

  # A user closes BubblePlay and opens it again while the host keeps running: the app must find the host again.
  Invoke-Test 'closing and reopening the app: the running host is found again' {
    Use-App 'host-ui'
    Wait-BbId 'this-pc.let-connect' 30
    Stop-E2EApp 'host-ui'
    $null = Start-E2EApp $Kit $RunDir $LogDir 'host-ui'
    try { Wait-BbId 'this-pc.let-connect' 40 }
    catch {
      $pipes = @([IO.Directory]::GetFiles('\\.\pipe\') | Where-Object { $_ -like '*bubbleplay*' })
      $procs = @(Get-Process -Name bubbleplay_app -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Id) started $($_.StartTime.ToString('HH:mm:ss'))" })
      $second = try { $p2 = Open-DevicesPipe; $p2.Pump(1500); $r = "a second client connects, host says: $((@($p2.Events) | ForEach-Object { $_.type }) -join ',')"; $p2.Close(); $r } catch { "a second client cannot connect: $_" }
      Write-Info "reopen diagnostics: apps [$($procs -join '; ')]; $second"
      New-Item -ItemType Directory -Force (Join-Path $Out 'state') | Out-Null
      Set-Content (Join-Path $Out 'state\pipes-after-reopen.txt') (@("host process alive: $(Test-Tracked 'host')", "apps: $($procs -join '; ')", $second) + $pipes)
      throw "after reopening, the app does not find the host (host process alive: $(Test-Tracked 'host'); pipes: $($pipes -join ', '); apps: $($procs -join '; '); $second): $_"
    }
    Assert-True (Test-Tracked 'host') 'the host is still running'
  }
  # The strip, the settings and the keys are tested in one session: it costs about a minute to reach the picture.
  $script:Mark = 0

  Invoke-Test 'connect: a picture arrives and the session says Connected' {
    Connect-Session
    Assert-True (Test-RelayPresence $Relay $HostInfo.PcId) 'the relay still reports the PC online'
  }

  Invoke-Test 'real keys arrive on the PC once each and in order' {
    # Work mode: the keyboard goes to the PC after a click on the picture.
    Send-Click (Get-ViewerPid) 0.5 0.6
    Start-Sleep -Milliseconds 500
    $vks = [uint16[]]((1..3) | ForEach-Object { 0x51, 0x41, 0x57, 0x53, 0x45, 0x44, 0x52, 0x46, 0x54, 0x47 })   # Q A W S E D R F T G, three times
    $mark = Get-HostInputCount
    Send-Keys (Get-ViewerPid) $vks 15
    $null = Wait-Until { @(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'key' }).Count -ge 2 * $vks.Count } 20 'the host records every key press and release'
    $keys = @(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'key' })
    $downs = @($keys | Where-Object { ($_.flags -band 2) -eq 0 } | ForEach-Object { Get-KeyId $_ })
    $ups = @($keys | Where-Object { ($_.flags -band 2) -ne 0 } | ForEach-Object { Get-KeyId $_ })
    $want = @($vks | ForEach-Object { [int][E2eInput]::Scan($_) })
    Assert-Equal ($downs -join ',') ($want -join ',') 'the key presses on the PC (scan codes, in order)'
    Assert-Equal ($ups -join ',') ($want -join ',') 'the key releases on the PC (scan codes, in order)'
  }

  Invoke-Test 'a click lands where it was made, and the wheel arrives' {
    $client = Get-AppClient (Get-ViewerPid)
    $mark = Get-HostInputCount
    Send-Click (Get-ViewerPid) 0.25 0.7
    $null = Wait-Until { @(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_LEFTUP) }).Count -ge 1 } 15 'the host records the click'
    $rec = @(Get-HostInputSince $mark)
    $down = $rec | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_LEFTDOWN) } | Select-Object -First 1
    Assert-True $down 'the host records a button press'
    $idx = [Array]::IndexOf($rec, $down)
    $move = $rec[0..$idx] | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_ABSOLUTE) } | Select-Object -Last 1
    Assert-True $move 'the press has an absolute position'
    $want = Get-ExpectedHostPoint $client 0.25 0.7
    Write-Info ("click: host got {0:N3},{1:N3}; expected {2:N3},{3:N3}" -f ($move.dx / 65535), ($move.dy / 65535), $want.X, $want.Y)
    $detail = ('host got {0:N3},{1:N3}, expected {2:N3},{3:N3} (client {4}x{5}, host screen {6}x{7})' -f ($move.dx / 65535), ($move.dy / 65535), $want.X, $want.Y, $client.W, $client.H, $want.ScreenW, $want.ScreenH)
    Assert-True ([Math]::Abs($move.dx / 65535 - $want.X) -lt 0.04) "the click is at the right horizontal place on the PC: $detail"
    Assert-True ([Math]::Abs($move.dy / 65535 - $want.Y) -lt 0.04) "the click is at the right vertical place on the PC: $detail"
    $mark = Get-HostInputCount
    Send-Wheel (Get-ViewerPid) 3
    $null = Wait-Until { @(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_WHEEL) }).Count -ge 1 } 15 'the host records the wheel'
    $sum = (@(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_WHEEL) }) | Measure-Object data -Sum).Sum
    Assert-True ($sum -gt 0) "the wheel turns the right way on the PC (sum $sum)"
  }

  Invoke-Test 'Settings and its dropdown react to clicks and Escape, and nothing reaches the PC' {
    Use-App 'viewer'
    Ensure-Strip
    $mark = Get-HostInputCount
    Click-Node 'session-settings'
    Wait-BbContains 'Stream metrics' 10
    $labelsBefore = @(Get-BbNodes | ForEach-Object { $_.Label })
    Click-Node 'session-scroll-speed'
    Start-Sleep -Milliseconds 700
    $opened = @(Get-BbNodes | ForEach-Object { $_.Label } | Where-Object { $_ -and $labelsBefore -notcontains $_ })
    Assert-True ($opened.Count -ge 1) 'the dropdown shows its options'
    Send-Escape (Get-ViewerPid)
    Start-Sleep -Milliseconds 700
    $labelsAfter = @(Get-BbNodes | ForEach-Object { $_.Label })
    Assert-True (@($opened | Where-Object { $labelsAfter -contains $_ }).Count -eq 0) 'Escape closes the dropdown'
    Assert-True (Test-BbContains 'Stream metrics') 'Escape closed only the dropdown, not Settings'
    Send-Escape (Get-ViewerPid)
    $null = Wait-Until { -not (Test-BbContains 'Stream metrics') } 10 'a second Escape closes Settings'
    $leaked = @(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'key' -or ($_.kind -eq 'mouse' -and ($_.flags -band ($MOUSE_LEFTDOWN -bor $MOUSE_LEFTUP -bor $MOUSE_WHEEL))) })
    Assert-Equal $leaked.Count 0 'keys and clicks that reached the PC from Settings'
  }

  Invoke-Test 'Leave returns to the main screen and the PC is remembered' {
    Leave-Session
    Assert-True (Test-Path (Join-Path $script:Apps['viewer'].Data 'BubblePlay\viewer\last-used-pc')) 'the app remembers the PC it just used'
  }

  Invoke-Test 'keys still arrive once and in order while the picture recovers from decoder errors' {
    # The viewer's software decoder refuses every 40th picture (its test switch), so the session keeps recovering.
    $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost -ExtraEnv @{ BUBBLEPLAY_SOFT_DAMAGE = '40' }
    Use-App 'viewer'
    Connect-Session
    Send-Click (Get-ViewerPid) 0.5 0.6
    Start-Sleep -Milliseconds 500
    $vks = [uint16[]]((1..6) | ForEach-Object { 0x51, 0x41, 0x57, 0x53, 0x45, 0x44, 0x52, 0x46, 0x54, 0x47 })
    $mark = Get-HostInputCount
    for ($round = 0; $round -lt 4; $round++) { Send-Keys (Get-ViewerPid) $vks[($round * 15)..($round * 15 + 14)] 40; Start-Sleep -Milliseconds 400 }
    $null = Wait-Until { @(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'key' }).Count -ge 2 * 60 } 20 'the host records every key press and release'
    $keys = @(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'key' })
    $downs = @($keys | Where-Object { ($_.flags -band 2) -eq 0 } | ForEach-Object { Get-KeyId $_ })
    $want = @($vks[0..59] | ForEach-Object { [int][E2eInput]::Scan($_) })
    Assert-Equal ($downs -join ',') ($want -join ',') 'the key presses on the PC while the picture recovers'
    $logs = Get-ChildItem $script:Apps['viewer'].Data -Recurse -File -ErrorAction SilentlyContinue | Select-String -Pattern 'decoder error #3' -List
    Assert-True $logs 'the viewer logged at least three decoder errors, so the recovery really happened'
    Leave-Session
  }
}
