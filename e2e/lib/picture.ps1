# What the viewer's picture shows at a client pixel, read from the window's own pixels (not from a model of the zoom).
# The pattern is drawn by e2e/tools/pattern-window.ps1: cells 1/16 of the desktop's width, black lines between them, one flat colour per cell.
Add-Type -AssemblyName System.Drawing

function Start-PatternWindow {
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
# The two black lines on both sides of a pixel along one axis: their centres, as positions along that axis. $Line is the
# fixed other coordinate. A pixel on a line counts as being at that line.
function Find-Lines($Bmp, [int]$Pos, [int]$Line, [bool]$Horizontal) {
  $dark = { param($i) if ($Horizontal) { Get-Dark $Bmp $i $Line } else { Get-Dark $Bmp $Line $i } }
  $max = if ($Horizontal) { $Bmp.Width } else { $Bmp.Height }
  $first = $null; $last = $null
  for ($i = $Pos; $i -ge 0 -and $null -eq $first; $i--) {
    if (& $dark $i) { $a = $i; while (($a - 1) -ge 0 -and (& $dark ($a - 1))) { $a-- }; $first = [pscustomobject]@{ Centre = ($a + $i) / 2.0; End = $i } }
  }
  if ($null -eq $first) { return $null }
  # The right-hand line: after the run that holds $Pos (if any), the next dark run.
  $j = [Math]::Max($Pos, $first.End) + 1
  while ($j -lt $max -and (& $dark $j)) { $j++ }
  for (; $j -lt $max -and $null -eq $last; $j++) {
    if (& $dark $j) { $b = $j; while (($b + 1) -lt $max -and (& $dark ($b + 1))) { $b++ }; $last = ($j + $b) / 2.0 }
  }
  if ($null -eq $last) { return $null }
  [pscustomobject]@{ Low = $first.Centre; High = $last }
}

# The desktop fraction (x, y) the picture shows at client pixel ($X, $Y), or $null when it cannot be read there.
function Read-PicturePoint($Bmp, [int]$X, [int]$Y) {
  $row = $Y; if ((Get-Dark $Bmp ($X - 12) $Y) -and (Get-Dark $Bmp ($X + 12) $Y)) { $row = $Y + 14 }
  $col = $X; if ((Get-Dark $Bmp $X ($Y - 12)) -and (Get-Dark $Bmp $X ($Y + 12))) { $col = $X + 14 }
  $h = Find-Lines $Bmp $X $row $true
  $v = Find-Lines $Bmp $Y $col $false
  if (-not $h -or -not $v) { return $null }
  $c = $Bmp.GetPixel([int](($h.Low + $h.High) / 2), [int](($v.Low + $v.High) / 2))
  $digit = { param($n) [int][Math]::Round(($n - 80) / 28.0) }
  $idx = (& $digit $c.R) + 6 * (& $digit $c.G) + 36 * (& $digit $c.B)
  $cx = $idx % 16; $cy = [Math]::Floor($idx / 16)
  Add-Type -AssemblyName System.Windows.Forms
  $s = [Windows.Forms.SystemInformation]::VirtualScreen
  [pscustomobject]@{
    X = ($cx + ($X - $h.Low) / ($h.High - $h.Low)) * $script:PatternCell / $s.Width
    Y = ($cy + ($Y - $v.Low) / ($v.High - $v.Low)) * $script:PatternCell / $s.Height
    Cell = "$cx,$cy"
  }
}
