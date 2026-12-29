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
  # The strip may be on its way in or out after the mouse moved: look for a moment before the toggle flips it the wrong way.
  for ($i = 0; $i -lt 6; $i++) { if (Test-BbId 'session-settings') { return }; Start-Sleep -Milliseconds 500 }
  Tap-Id 'ToggleStripIntent'
  try { Wait-BbId 'session-settings' 4 } catch { Tap-Id 'ToggleStripIntent'; Wait-BbId 'session-settings' 8 }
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
# Waits until the host sends a crop newer than $Mark. A host that cannot crop (its scaler fails, as on a machine with no
# video device) or a viewer that sends no crop request cannot show a crop: that is noted in $script:CropSkip with the host's
# own words and the test ends as skipped, never as passed. A crop that fails for any other reason fails the test.
function Wait-RealCrop([int]$Mark, [string]$What) {
  $wait = if ($script:CropSkip) { 3 } else { 25 }
  try { $null = Wait-Until { (Get-CropCount) -gt $Mark -or @(Get-HostLogLines 'cannot crop').Count -gt 0 -or @(Get-HostLogLines 'target texture preparation failed').Count -gt 0 } $wait "the host sends a crop ($What)" } catch { Write-Info "no crop yet ($What)" }
  $refused = @(Get-HostLogLines 'cannot crop') + @(Get-HostLogLines 'target texture preparation failed') + @(Get-HostLogLines 'scaler-fallback')
  if ((Get-CropCount) -le $Mark -and $refused.Count -eq 0 -and @(Get-HostLogLines 'WSS viewport').Count -le $script:ViewportMark) {
    if (-not $script:CropSkip) { $script:CropSkip = "the viewer sent the host no crop request after the zoom ($What): crop requests are off in this build (CROP_REQUESTS in client-win/src/net/controls/sharp.rs)" }
    return
  }
  if ($refused.Count -gt 0 -and (Get-CropCount) -le $Mark) {
    if (-not $script:CropSkip) { $script:CropSkip = ("the host cannot crop on this machine ($What; desktop {0}x{1}): {2}" -f $script:Desktop.W, $script:Desktop.H, (($refused | ForEach-Object { $_.Substring([Math]::Max(0, $_.IndexOf('"msg"'))) }) -join ' | ')) }
    return
  }
  $last = @(Get-HostLogLines 'WSS viewport') | Select-Object -Last 1
  if ((Get-CropCount) -le $Mark -and $last -match '"crop_width":(\d+)' -and [int]$Matches[1] -ge $script:Desktop.W) {
    # The host keeps the whole desktop in view: its mode is the desktop's own size ("native"), so it never crops here.
    if (-not $script:CropSkip) { $script:CropSkip = "the host shows the whole desktop at this zoom ($What; desktop {0}x{1}, its mode is not smaller): it does not crop on this machine" -f $script:Desktop.W, $script:Desktop.H }
    return
  }
  $viewport = @(Get-HostLogLines 'viewport') | Select-Object -Last 6
  Assert-True ($refused.Count -eq 0) ("the host answers it cannot crop ($What): " + ($refused -join ' | '))
  Assert-True ((Get-CropCount) -gt $Mark) ("the host sends a crop ($What); its viewport log: " + ($viewport -join ' | '))
}

# Puts the pointer on a client pixel, lets the view follow it, reads what the picture shows there (the window's own pixels),
# clicks at that pixel and checks the host got the click at that place of the desktop. A click is made only when the picture was
# read twice, a moment apart, with the same place at the pixel (the view was at rest): the click and the reading are of the
# same view state. Two faults are told apart: black (the picture has nothing for a part of the window) and a
# wrong place (the click went elsewhere than the picture showed). A picture that never comes to rest is a third.
function Read-StablePoint([int]$AppPid, [int]$Px, [int]$Py, [string]$Label, [string]$Name) {
  $deadline = (Get-Date).AddSeconds(8); $shot = 0; $last = $null; $result = $null; $blackRun = 0
  while ((Get-Date) -lt $deadline) {
    $bmp = Get-AppPicture $AppPid
    try {
      $black = Get-BlackShare $bmp
      $shown = Read-PicturePoint $bmp $Px $Py
      if ($shot -lt 2 -or $black -ge 0.3 -or -not $shown) { $bmp.Save((Join-Path $Out "state\zoom-$Name-$shot.png"), [Drawing.Imaging.ImageFormat]::Png) }
    } finally { $bmp.Dispose() }
    $shot++
    # One black sample can be the frame of a new crop a moment before its place is known; black in two in a row is a fault.
    $blackRun = if ($black -ge 0.3) { $blackRun + 1 } else { 0 }
    Assert-True ($blackRun -lt 2) ("black: {0:P0} of the window has no picture ($Label; see state\zoom-$Name-$($shot - 1).png)" -f $black)
    if ($shown -and $last -and [Math]::Abs($shown.X - $last.X) -lt 0.004 -and [Math]::Abs($shown.Y - $last.Y) -lt 0.004) { $result = $shown; break }
    $last = $shown
    Start-Sleep -Milliseconds 150
  }
  Assert-True $result "the picture comes to rest with a readable place at the pixel to click ($Label; see state\zoom-$Name-$($shot - 1).png)"
  $result
}

function Test-ClickInView([string]$Label, [double]$Fx, [double]$Fy, [int]$SettleMs) {
  $appPid = Get-ViewerPid
  $client = Get-AppClient $appPid
  $px = [int][Math]::Round($client.W * $Fx); $py = [int][Math]::Round($client.H * $Fy)
  Move-PointerPx $appPid $px $py
  Start-Sleep -Milliseconds $SettleMs
  $name = ("p{0}-" -f $script:PassNo) + ($Label -replace '[^0-9A-Za-z]+', '-')
  New-Item -ItemType Directory -Force (Join-Path $Out 'state') | Out-Null
  $shown = Read-StablePoint $appPid $px $py $Label $name
  $mark = Get-HostInputCount
  Send-ClickPx $appPid $px $py
  $null = Wait-Until { @(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_LEFTUP) }).Count -ge 1 } 15 "the host records the click ($Label)"
  $rec = @(Get-HostInputSince $mark)
  $down = $rec | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_LEFTDOWN) } | Select-Object -First 1
  Assert-True $down "the host records a button press ($Label)"
  $idx = [Array]::IndexOf($rec, $down)
  $move = $rec[0..$idx] | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_ABSOLUTE) } | Select-Object -Last 1
  Assert-True $move "the press has an absolute position ($Label)"
  $detail = ('{0}: host got {1:N3},{2:N3}, the picture showed {3:N3},{4:N3} there (cell {5}, client {6}x{7})' -f $Label, ($move.dx / 65535), ($move.dy / 65535), $shown.X, $shown.Y, $shown.Cell, $client.W, $client.H)
  Write-Info $detail
  Assert-True ([Math]::Abs($move.dx / 65535 - $shown.X) -lt 0.008) "the click is at the place the picture showed (horizontal): $detail"
  Assert-True ([Math]::Abs($move.dy / 65535 - $shown.Y) -lt 0.008) "the click is at the place the picture showed (vertical): $detail"
}

function Connect-Session {
  Use-App 'viewer'
  $connect = Get-BbNodes | Where-Object { $_.Ident -like 'home.pc.connect.*' } | Select-Object -First 1
  Assert-True $connect 'the PC row has a Connect button'
  Tap-Id $connect.Ident
  # The old app of the compat suite (alpha.4) says "Waiting for video" instead of "Starting video".
  $null = Wait-Until { -not (Test-BbContains 'Starting video') -and -not (Test-BbContains 'Waiting for video') -and (Test-BbContains 'Connected') } 60 'the session shows "Connected" and no longer waits for video'
  Save-Screen (Join-Path $Out 'state\session-connected.png')
}
function Leave-Session {
  Use-App 'viewer'
  Ensure-Strip
  Click-Node 'session-leave'
  Wait-BbContains 'Your PCs' 20
}

# A quality smaller than the desktop, in a fresh session: with a desktop of 1280 or more Balanced (1280x720), below that only
# Data Saver (960x540) is smaller; a host crops only when its mode is smaller than the desktop (never in "native" mode).
function Set-ZoomQuality {
  if ($script:QualitySet) { return }
  $script:QualitySet = $true
  $q = if ($script:Desktop.W -lt 1280) { 'Data Saver' } else { 'Balanced' }
  Use-App 'viewer'
  Ensure-Strip; Click-Node 'session-settings'; Wait-BbContains 'Stream metrics' 10
  Click-Node 'session-quality'; Start-Sleep -Milliseconds 700; Tap-Label $q
  Send-Escape (Get-ViewerPid); Leave-Session; Connect-Session
  Write-Info "quality set to $q for a desktop of $($script:Desktop.W)x$($script:Desktop.H)"
}

# One pass of the zoom click case (Sharp zoom: Ctrl + wheel zooms around the pointer, the view then follows the PC's cursor, and
# the host sends only the part in view, a crop). The PC shows a coded pattern (always on top, mouse passes through), so the
# picture the viewer draws says which desktop place is under every pixel; that is read from the viewer's own pixels right before
# each click and compared with the point the host recorded.
function Invoke-ZoomClickPass {
  Use-App 'viewer'
  Set-ZoomQuality
  $appPid = Get-ViewerPid
  $script:ViewportMark = @(Get-HostLogLines 'WSS viewport').Count
  $script:CropSkip = $null
  Start-PatternWindow
  try {
    $client = Get-AppClient $appPid
    # The pattern, the window's pixels and the reading are checked first on the whole picture, where nothing is zoomed.
    Test-ClickInView '1x before the zoom at 0.4,0.5' 0.4 0.5 500
    Move-PointerPx $appPid ($client.W * 0.5) ($client.H * 0.5)
    Start-Sleep -Milliseconds 1500
    $crops = Get-CropCount
    Send-CtrlWheel $appPid 10
    Wait-RealCrop $crops '2x'
    foreach ($p in @(@(0.5, 0.5), @(0.15, 0.2), @(0.85, 0.8))) { Test-ClickInView ("2x at {0},{1}" -f $p[0], $p[1]) $p[0] $p[1] 1500 }
    $crops = Get-CropCount
    Send-CtrlWheel $appPid 20
    Wait-RealCrop $crops '4x'
    foreach ($p in @(@(0.5, 0.5), @(0.15, 0.2), @(0.85, 0.8))) { Test-ClickInView ("4x at {0},{1}" -f $p[0], $p[1]) $p[0] $p[1] 1500 }
    # Out to 2x again; a click right after a pan: the pointer moves, the view follows, the new crop may not be there yet.
    $crops = Get-CropCount
    Send-CtrlWheel $appPid -20
    Wait-RealCrop $crops '2x again'
    Start-Sleep -Milliseconds 1500
    $before = Get-CropCount
    Test-ClickInView 'right after a pan, 2x at 0.8,0.25' 0.8 0.25 150
    Write-Info ("crops sent since the pan: {0} (0 means the click was made before the new crop arrived)" -f ((Get-CropCount) - $before))
    # Zoom out: the picture is the whole desktop again.
    Send-CtrlWheel $appPid -10
    Start-Sleep -Milliseconds 2000
    Test-ClickInView '1x at 0.3,0.6' 0.3 0.6 500
    if ($script:CropSkip) { throw "E2E-SKIP: the clicks on the enlarged picture and at 1x matched what the picture showed, but no crop was shown: $script:CropSkip" }
  } finally {
    try { Send-CtrlWheel $appPid -30 } catch { Write-Info "zoom reset skipped: $_" }
    if (-not $script:RealPc) { Stop-PatternWindow }
    Start-Sleep -Milliseconds 1000
  }
}

function Invoke-Suite-session {
  # The desktop changes size after the host started, as a game or the user does: the host reads the size when it starts and
  # must map clicks by the size the picture has now (the click test below fails on the old size: 1024/1920 of the place).
  $script:Desktop = if ($script:RealPc) { Get-DesktopSize } else { Set-DesktopSize 1920 1080 }
  $null = Start-E2EApp $Kit $RunDir $LogDir 'host-ui'
  $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost
  foreach ($a in 'host-ui', 'viewer') { Use-App $a; Run-J 'first-run' }
  $null = Pair-ByHand
  # On a person's PC the coded pattern covers the desktop from here on, so nothing of the PC is ever in the picture or in a screenshot.
  if ($script:RealPc) { Start-PatternWindow }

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
    if ($script:RealPc) {
      # The desktop may have several monitors: the place is read from the picture's own pixels, not modelled.
      Test-ClickInView '1x click at 0.25,0.7' 0.25 0.7 500
      $mark = Get-HostInputCount
      Send-Wheel (Get-ViewerPid) 3
      $null = Wait-Until { @(Get-HostInputSince $mark | Where-Object { $_.kind -eq 'mouse' -and ($_.flags -band $MOUSE_WHEEL) }).Count -ge 1 } 15 'the host records the wheel'
      return
    }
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

  $passes = if ($script:RealPc) { $script:Passes } else { 1 }
  foreach ($pass in 1..$passes) {
    $title = 'clicks land where the picture shows them while it is zoomed and the host sends a crop, and after zooming out'
    if ($passes -gt 1) { $title += " (pass $pass of $passes)" }
    $script:PassNo = $pass
    Invoke-Test $title { Invoke-ZoomClickPass }
  }
  if ($script:RealPc) { return }   # the rest of the suite is for the runners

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
