# Shared helpers of the end-to-end tests. Dot-sourced by run.ps1; nothing here starts a process on its own.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:Tracked = [System.Collections.Generic.List[object]]::new()
$script:Secrets = [System.Collections.Generic.List[string]]::new()
$script:StepNo = 0

function Write-Step([string]$Text) {
  $script:StepNo++
  Write-Host ("`n[{0:HH:mm:ss}] #{1} {2}" -f (Get-Date), $script:StepNo, $Text)
}

function Write-Info([string]$Text) { Write-Host ("[{0:HH:mm:ss}] {1}" -f (Get-Date), $Text) }

function Add-Secret([string]$Value) {
  if ($Value -and $Value.Length -ge 8) { $script:Secrets.Add($Value) }
}

# The suffix of the test host's own pipe (and event) names, and of the pipe name the test's app and observer look for:
# the host built with test-input-sink uses BUBBLEPLAY_TEST_PIPE_SUFFIX, so it never shares a name with an installed host.
$script:HostPipeSuffix = 'e2ehost'

# Refuses to run anywhere but a machine made for tests: never the owner's PC, never next to an installed BubblePlay.
function Assert-TestMachine {
  $problems = [System.Collections.Generic.List[string]]::new()
  if ($env:GITHUB_ACTIONS -ne 'true' -and $env:E2E_TEST_MACHINE -ne '1') {
    $problems.Add('this is neither a GitHub Actions runner nor a machine marked with E2E_TEST_MACHINE=1')
  }
  $names = 'bubbleplay_app', 'bubbleplay-host', 'bubbleplay_tray', 'bubbleplay-tray', 'bubbleplay_client', 'bubbleplay_secure_helper', 'bubbleplay_admin_agent', 'bp-relay'
  foreach ($n in $names) {
    if (Get-Process -Name $n -ErrorAction SilentlyContinue) { $problems.Add("a process named $n is running") }
  }
  $pipes = [System.IO.Directory]::GetFiles('\\.\pipe\') | Where-Object { $_ -like '*bubbleplay-devices-v1-*' }
  if ($pipes) { $problems.Add('a BubblePlay host is already serving its Devices pipe') }
  $uninstall = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall', 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'
  $found = Get-ChildItem $uninstall -ErrorAction SilentlyContinue | Get-ItemProperty -ErrorAction SilentlyContinue |
    Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -like '*BubblePlay*' }
  if ($found) { $problems.Add('BubblePlay is installed (uninstall entry found)') }
  foreach ($d in (Join-Path $env:ProgramFiles 'BubblePlay'), (Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay')) {
    if (Test-Path $d) { $problems.Add("an install folder exists: $d") }
  }
  if ($problems.Count) {
    throw ("Refusing to run the end-to-end tests:`n  - " + ($problems -join "`n  - "))
  }
}

function New-RandomHex([int]$Bytes = 32) {
  $b = [byte[]]::new($Bytes)
  [System.Security.Cryptography.RandomNumberGenerator]::Fill($b)
  -join ($b | ForEach-Object { $_.ToString('x2') })
}

function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $l.Start(); $port = ([System.Net.IPEndPoint]$l.LocalEndpoint).Port; $l.Stop(); $port
}

function Wait-Until([scriptblock]$Condition, [int]$TimeoutSec, [string]$What, [int]$PollMs = 200) {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while ($true) {
    $r = $null
    try { $r = & $Condition } catch { $r = $null }
    if ($r) { return $r }
    if ($sw.Elapsed.TotalSeconds -ge $TimeoutSec) { throw "Timed out after ${TimeoutSec}s waiting for: $What" }
    Start-Sleep -Milliseconds $PollMs
  }
}

# Starts a process we own, with output in files, and remembers it so Stop-AllTracked can end exactly these.
# The environment is set for this PowerShell process only while the child starts, then put back.
function Start-Tracked([string]$Name, [string]$File, [string[]]$ArgList, [hashtable]$Environment, [string]$LogDir, [string]$WorkDir) {
  New-Item -ItemType Directory -Force $LogDir | Out-Null
  $saved = @{}
  foreach ($k in $Environment.Keys) {
    $saved[$k] = [Environment]::GetEnvironmentVariable($k, 'Process')
    [Environment]::SetEnvironmentVariable($k, [string]$Environment[$k], 'Process')
  }
  try {
    $sp = @{ FilePath = $File; WorkingDirectory = $WorkDir; PassThru = $true; WindowStyle = 'Hidden'
      RedirectStandardOutput = (Join-Path $LogDir "$Name.out.log"); RedirectStandardError = (Join-Path $LogDir "$Name.err.log") }
    if ($ArgList -and $ArgList.Count) { $sp.ArgumentList = $ArgList }
    $p = Start-Process @sp
  } finally {
    foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k], 'Process') }
  }
  $script:Tracked.Add([pscustomobject]@{ Name = $Name; Id = $p.Id; Process = $p })
  Write-Info "started $Name (pid $($p.Id))"
  $p
}

function Track-Pid([string]$Name, [int]$ProcessId) {
  $script:Tracked.Add([pscustomobject]@{ Name = $Name; Id = $ProcessId; Process = $null })
}

# Ends the processes this run started, by id, children included. Never by image name.
function Stop-Tracked([string]$Name) {
  foreach ($t in @($script:Tracked | Where-Object { $_.Name -eq $Name })) { Stop-One $t }
}

function Stop-One($t) {
  try {
    $p = Get-Process -Id $t.Id -ErrorAction SilentlyContinue
    if ($p) {
      & taskkill.exe /PID $t.Id /T /F 2>&1 | Out-Null
      $null = $p.WaitForExit(5000)
      Write-Info "stopped $($t.Name) (pid $($t.Id))"
    }
  } catch { Write-Info "could not stop $($t.Name): $_" }
  $script:Tracked.Remove($t) | Out-Null
}

function Stop-AllTracked {
  foreach ($t in @($script:Tracked | Sort-Object { $_.Name })) { Stop-One $t }
}

function Test-Tracked([string]$Name) {
  $t = $script:Tracked | Where-Object { $_.Name -eq $Name } | Select-Object -First 1
  [bool]($t -and (Get-Process -Id $t.Id -ErrorAction SilentlyContinue))
}

function Save-Screen([string]$Path) {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $bmp = [System.Drawing.Bitmap]::new($b.Width, $b.Height)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  New-Item -ItemType Directory -Force (Split-Path $Path) | Out-Null
  $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
}
