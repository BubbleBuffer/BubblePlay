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

# The lines of the host's log (JSON lines in the run's log folder) that contain $Text.
function Get-HostLogLines([string]$Text) {
  $dir = Join-Path $LogDir 'host-jsonl'
  if (-not (Test-Path $dir)) { return @() }
  @(Get-ChildItem $dir -Filter 'host-*.jsonl' -ErrorAction SilentlyContinue | ForEach-Object {
      $fs = [IO.File]::Open($_.FullName, 'Open', 'Read', 'ReadWrite')
      try { (New-Object IO.StreamReader($fs)).ReadToEnd() -split "`n" } finally { $fs.Dispose() }
    } | Where-Object { $_.Contains($Text) })
}
# How many times the host has started sending a crop (its media-view crop is active after the IDR frame).
function Get-CropCount { @(Get-HostLogLines 'viewport activated after IDR').Count }
# Waits until the host sends a crop newer than $Mark. A host that cannot crop says so in its log; that fails the test with
# what the host answered, it is never faked.
function Wait-RealCrop([int]$Mark, [string]$What) {
  try { $null = Wait-Until { (Get-CropCount) -gt $Mark -or @(Get-HostLogLines 'cannot crop').Count -gt 0 } 25 "the host sends a crop ($What)" } catch { Write-Info "no crop yet ($What)" }
  $refused = @(Get-HostLogLines 'cannot crop')
  $viewport = @(Get-HostLogLines 'viewport') | Select-Object -Last 6
  Assert-True ($refused.Count -eq 0) ("the host answers it cannot crop ($What): " + ($refused -join ' | '))
  Assert-True ((Get-CropCount) -gt $Mark) ("the host sends a crop ($What); its viewport log: " + ($viewport -join ' | '))
}

# Where the picture's view sits after the zoom follows the pointer, as the app's VideoZoom does: the pointer's place on the
# desktop is centred as far as the zoomed picture covers the area. Returns the desktop fraction a client pixel shows then.
function Get-ZoomedHostPoint($Client, [double]$Zoom, [double]$CursorX, [double]$CursorY, [double]$ClickX, [double]$ClickY) {
  Add-Type -AssemblyName System.Windows.Forms
  $b = [Windows.Forms.SystemInformation]::VirtualScreen
  $aw = [double]$Client.W; $ah = [double]$Client.H
  $s = [Math]::Min($aw / $b.Width, $ah / $b.Height)
  $pw = $b.Width * $s; $ph = $b.Height * $s
  $ox = ($aw - $pw) / 2; $oy = ($ah - $ph) / 2
  $axis = {
    param([double]$value, [double]$view, [double]$start, [double]$size)
    $scaled = $size * $Zoom
    if ($scaled -lt $view) { return ($view - $scaled) / 2 - $start * $Zoom }
    [Math]::Min(-$start * $Zoom, [Math]::Max($view - ($start + $size) * $Zoom, $value))
  }
  $atX = ($Client.X + $CursorX - $b.Left) / $b.Width; $atY = ($Client.Y + $CursorY - $b.Top) / $b.Height
  $offX = & $axis ($aw / 2 - ($ox + $atX * $pw) * $Zoom) $aw $ox $pw
  $offY = & $axis ($ah / 2 - ($oy + $atY * $ph) * $Zoom) $ah $oy $ph
  $fx = (($ClickX - $offX) / $Zoom - $ox) / $pw; $fy = (($ClickY - $offY) / $Zoom - $oy) / $ph
  [pscustomobject]@{ X = [Math]::Min(1.0, [Math]::Max(0.0, $fx)); Y = [Math]::Min(1.0, [Math]::Max(0.0, $fy)) }
}

# Puts the pointer on a client pixel, lets the view follow it, clicks there and checks where the host got the click.
function Test-ClickInView([double]$Zoom, [double]$Fx, [double]$Fy, [int]$SettleMs, [string]$Label) {
  $appPid = Get-ViewerPid
  $client = Get-AppClient $appPid
  $px = [Math]::Round($client.W * $Fx); $py = [Math]::Round($client.H * $Fy)
  Move-PointerPx $appPid $px $py
  Start-Sleep -Milliseconds $SettleMs
  $mark = Get-HostInputCount
  Send-ClickPx $appPid $px $py
  $null = Wait-Until { @(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_LEFTUP) }).Count -ge 1 } 15 "the host records the click ($Label)"
  $rec = @(Get-HostInputSince $mark)
  $down = $rec | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_LEFTDOWN) } | Select-Object -First 1
  Assert-True $down "the host records a button press ($Label)"
  $idx = [Array]::IndexOf($rec, $down)
  $move = $rec[0..$idx] | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_ABSOLUTE) } | Select-Object -Last 1
  Assert-True $move "the press has an absolute position ($Label)"
  $want = if ($Zoom -le 1.0) { Get-ExpectedHostPoint $client $Fx $Fy } else { Get-ZoomedHostPoint $client $Zoom $px $py $px $py }
  $detail = ('{0}: host got {1:N3},{2:N3}, the picture shows {3:N3},{4:N3} there (zoom {5:N1}, client {6}x{7})' -f $Label, ($move.dx / 65535), ($move.dy / 65535), $want.X, $want.Y, $Zoom, $client.W, $client.H)
  Write-Info $detail
  Assert-True ([Math]::Abs($move.dx / 65535 - $want.X) -lt 0.04) "the click is at the right horizontal place on the PC: $detail"
  Assert-True ([Math]::Abs($move.dy / 65535 - $want.Y) -lt 0.04) "the click is at the right vertical place on the PC: $detail"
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

  Invoke-Test 'clicks land right while the picture is zoomed and the host sends a crop, and after zooming out' {
    # Sharp zoom: Ctrl + wheel zooms around the pointer, the view then follows the PC's cursor, and the host sends only the
    # part in view (a crop). A click is mapped over the whole desktop through the picture's current place, whatever the
    # crop is. Each point: the pointer goes there first so the view has followed it, then the click is made at that pixel.
    Use-App 'viewer'
    $appPid = Get-ViewerPid
    $client = Get-AppClient $appPid
    try {
      Move-PointerPx $appPid ($client.W * 0.5) ($client.H * 0.5)
      $crops = Get-CropCount
      Send-CtrlWheel $appPid 10
      Wait-RealCrop $crops '2x'
      foreach ($p in @(@(0.5, 0.5), @(0.15, 0.2), @(0.85, 0.8))) { Test-ClickInView 2.0 $p[0] $p[1] 1500 ("2x at {0},{1}" -f $p[0], $p[1]) }
      $crops = Get-CropCount
      Send-CtrlWheel $appPid 20
      Wait-RealCrop $crops '4x'
      foreach ($p in @(@(0.5, 0.5), @(0.15, 0.2), @(0.85, 0.8))) { Test-ClickInView 4.0 $p[0] $p[1] 1500 ("4x at {0},{1}" -f $p[0], $p[1]) }
      # Out to 2x again; a click right after a pan: the pointer moves, the view follows, the new crop is not there yet.
      $crops = Get-CropCount
      Send-CtrlWheel $appPid -20
      Wait-RealCrop $crops '2x again'
      Start-Sleep -Milliseconds 1500
      $before = Get-CropCount
      Test-ClickInView 2.0 0.8 0.25 150 'right after a pan, 2x at 0.8,0.25'
      Write-Info ("crops sent by the click: {0} (0 means the click was made before the new crop arrived)" -f ((Get-CropCount) - $before))
      # Zoom out: the picture is the whole desktop again.
      Send-CtrlWheel $appPid -10
      Start-Sleep -Milliseconds 2000
      Test-ClickInView 1.0 0.3 0.6 500 '1x at 0.3,0.6'
    } finally {
      Send-CtrlWheel $appPid -30
      Start-Sleep -Milliseconds 1000
    }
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
