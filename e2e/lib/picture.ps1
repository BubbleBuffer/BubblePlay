# What the viewer's picture shows at a client pixel, read from the window's own pixels (not from a model of the zoom).
# The pattern is drawn by e2e/tools/pattern-window.ps1: cells 1/16 of the desktop's width, black lines between them, one flat colour per cell.
Add-Type -AssemblyName System.Drawing

function Start-PatternWindow {
  if (Test-Tracked 'pattern') { return }
  $ready = Join-Path $RunDir 'pattern.ready'
  Remove-Item $ready -ErrorAction SilentlyContinue
  Add-Type -AssemblyName System.Windows.Forms
  $script:PatternCell = [int]([Windows.Forms.SystemInformation]::VirtualScreen.Width / 16)
  $null = Start-Tracked 'pattern' (Get-Process -Id $PID).Path @('-NoProfile', '-File', (Join-Path $PSScriptRoot '..\tools\pattern-window.ps1'), $ready, "$script:PatternCell") @{} $LogDir $RunDir
  $null = Wait-Until { Test-Path $ready } 30 'the pattern window is shown'
}
function Stop-PatternWindow { Stop-Tracked 'pattern' }

# The app window's client area as a bitmap.
function Get-AppPicture([int]$AppPid) {
  $c = Get-AppClient $AppPid
  $bmp = New-Object Drawing.Bitmap($c.W, $c.H)
  $g = [Drawing.Graphics]::FromImage($bmp)
  $hdc = $g.GetHdc()
  try { $ok = [E2eInput]::PrintClient([uint32]$AppPid, $hdc) } finally { $g.ReleaseHdc($hdc); $g.Dispose() }
  if (-not $ok) { throw 'could not read the app window' }
  $bmp
}

function Get-Dark($Bmp, [int]$X, [int]$Y) {
  if ($X -lt 0 -or $Y -lt 0 -or $X -ge $Bmp.Width -or $Y -ge $Bmp.Height) { return $false }
  $p = $Bmp.GetPixel($X, $Y); ($p.R + $p.G + $p.B) -lt 150
}

# The centres of the black lines along one row ($Horizontal: the row is at y = $Fixed) or one column of the bitmap, in order.
function Get-LineCentres($Bmp, [int]$Fixed, [bool]$Horizontal) {
  $max = if ($Horizontal) { $Bmp.Width } else { $Bmp.Height }
  $centres = [System.Collections.Generic.List[double]]::new()
  $start = -1
  for ($i = 0; $i -le $max; $i++) {
    $d = $false
    if ($i -lt $max) { $d = if ($Horizontal) { Get-Dark $Bmp $i $Fixed } else { Get-Dark $Bmp $Fixed $i } }
    if ($d -and $start -lt 0) { $start = $i }
    elseif (-not $d -and $start -ge 0) { $centres.Add(($start + $i - 1) / 2.0); $start = -1 }
  }
  , $centres
}

# A row (or column) near $Pos that crosses no line of the other direction: most of the sample points along it are not black.
function Find-ClearLine($Bmp, [int]$Pos, [bool]$Horizontal) {
  $span = if ($Horizontal) { $Bmp.Width } else { $Bmp.Height }
  $limit = if ($Horizontal) { $Bmp.Height } else { $Bmp.Width }
  foreach ($k in 0, 5, -5, 10, -10, 20, -20, 30, -30, 45, -45, 60, -60) {
    $f = $Pos + $k
    if ($f -lt 0 -or $f -ge $limit) { continue }
    $dark = 0
    foreach ($t in 1..9) { $q = [int]($span * $t / 10); if ($(if ($Horizontal) { Get-Dark $Bmp $q $f } else { Get-Dark $Bmp $f $q })) { $dark++ } }
    if ($dark -le 3) { return $f }
  }
  $null
}

# The position inside its cell (0..1) of a pixel, from the black lines along a clear row or column: the cell is as wide as the
# pitch of the lines; the nearest visible line is the cell's own edge or its far edge. Also returns the cell's left/upper edge.
function Get-CellFraction([double]$Pos, $Centres, [double]$Pitch) {
  $near = $null
  foreach ($c in $Centres) { if ($null -eq $near -or [Math]::Abs($c - $Pos) -lt [Math]::Abs($near - $Pos)) { $near = $c } }
  if ($null -eq $near) { return $null }
  $edge = if ($near -le $Pos) { $near } else { $near - $Pitch }
  [pscustomobject]@{ Edge = $edge; Fraction = [Math]::Min(1.0, [Math]::Max(0.0, ($Pos - $edge) / $Pitch)) }
}
function Get-Median($Values) { $v = @($Values | Sort-Object); if ($v.Count -eq 0) { return $null }; $v[[int][Math]::Floor($v.Count / 2)] }

# The desktop fraction (x, y) the picture shows at client pixel ($X, $Y), or $null when it cannot be read there. The cells are
# square on the desktop and the picture is scaled the same both ways, so one pitch serves both directions when only one
# line is in view (at 4x a cell is a quarter of the window).
function Read-PicturePoint($Bmp, [int]$X, [int]$Y) {
  $row = Find-ClearLine $Bmp $Y $true
  $col = Find-ClearLine $Bmp $X $false
  if ($null -eq $row -or $null -eq $col) { return $null }
  $vx = Get-LineCentres $Bmp $row $true
  $hy = Get-LineCentres $Bmp $col $false
  $pitchX = Get-Median @(for ($i = 1; $i -lt $vx.Count; $i++) { $vx[$i] - $vx[$i - 1] })
  $pitchY = Get-Median @(for ($i = 1; $i -lt $hy.Count; $i++) { $hy[$i] - $hy[$i - 1] })
  $pitch = if ($pitchX) { $pitchX } else { $pitchY }
  if (-not $pitch) { return $null }
  $fx = Get-CellFraction $X $vx $(if ($pitchX) { $pitchX } else { $pitch })
  $fy = Get-CellFraction $Y $hy $(if ($pitchY) { $pitchY } else { $pitch })
  if (-not $fx -or -not $fy) { return $null }
  # The cell's colour, sampled well inside the cell and inside the bitmap.
  $sx = [int][Math]::Min($Bmp.Width - 1, [Math]::Max(0, [Math]::Min([Math]::Max($X, $fx.Edge + 0.25 * $pitch), $fx.Edge + 0.75 * $pitch)))
  $sy = [int][Math]::Min($Bmp.Height - 1, [Math]::Max(0, [Math]::Min([Math]::Max($Y, $fy.Edge + 0.25 * $pitch), $fy.Edge + 0.75 * $pitch)))
  $c = $Bmp.GetPixel($sx, $sy)
  $digit = { param($n) [int][Math]::Round(($n - 80) / 28.0) }
  $idx = (& $digit $c.R) + 6 * (& $digit $c.G) + 36 * (& $digit $c.B)
  $cx = $idx % 16; $cy = [Math]::Floor($idx / 16)
  Add-Type -AssemblyName System.Windows.Forms
  $s = [Windows.Forms.SystemInformation]::VirtualScreen
  [pscustomobject]@{
    X = ($cx + $fx.Fraction) * $script:PatternCell / $s.Width
    Y = ($cy + $fy.Fraction) * $script:PatternCell / $s.Height
    Cell = "$cx,$cy"
  }
}

# The share of the window (below the strip at its top) that is black, from a grid of sample points. The pattern's black lines
# take about a tenth of it; a part of the desktop the viewer has no picture for takes much more.
function Get-BlackShare($Bmp) {
  $dark = 0; $n = 0
  foreach ($iy in 0..15) {
    foreach ($ix in 0..31) {
      $x = [int](($ix + 0.5) * $Bmp.Width / 32); $y = 48 + [int](($iy + 0.5) * ($Bmp.Height - 48) / 16)
      $n++; if (Get-Dark $Bmp $x $y) { $dark++ }
    }
  }
  $dark / $n
}
