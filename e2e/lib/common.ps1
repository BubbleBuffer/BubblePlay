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
    Assert-Alone
    $r = $null
    try { $r = & $Condition } catch { if ("$_" -like '*E2E-ABORT:*') { throw }; $r = $null }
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
  Write-PidFile $Name $p.Id
  Write-Info "started $Name (pid $($p.Id))"
  $p
}

function Track-Pid([string]$Name, [int]$ProcessId) {
  $script:Tracked.Add([pscustomobject]@{ Name = $Name; Id = $ProcessId; Process = $null })
  Write-PidFile $Name $ProcessId
}

# A run on a PC a person owns (-RealPc) lists every process it starts in a file, with the process's start time, so the launcher
# can end exactly these if the run dies or is aborted. Nothing is written when no file was asked for.
$script:PidFile = $null
function Write-PidFile([string]$Name, [int]$ProcessId) {
  if (-not $script:PidFile) { return }
  $p = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
  $start = if ($p) { $p.StartTime.ToFileTimeUtc() } else { 0 }
  [IO.File]::AppendAllText($script:PidFile, "$Name $ProcessId $start`n")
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
  if ($script:RealPc) { Save-AppWindow $Path; return }   # a person's PC: never the whole desktop, only the test app's window
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $bmp = [System.Drawing.Bitmap]::new($b.Width, $b.Height)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  New-Item -ItemType Directory -Force (Split-Path $Path) | Out-Null
  $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
}

# The test app's own window as a picture (the viewer's if there is one), for the run on a person's PC.
function Save-AppWindow([string]$Path) {
  $app = if ($script:Apps.ContainsKey('viewer')) { $script:Apps['viewer'] } else { $script:Apps.Values | Select-Object -First 1 }
  if (-not $app) { return }
  $bmp = Get-AppPicture $app.Pid
  New-Item -ItemType Directory -Force (Split-Path $Path) | Out-Null
  $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}

# The settings that keep the test host and the test apps away from an installed BubblePlay (e2e/README.md, "Host and viewer on
# one desktop"). On a person's PC the run stops when one is missing, before the app connects to anything.
function Assert-Isolation([hashtable]$Settings, [string[]]$PathKeys, [string]$RunDir, [string]$Who) {
  $missing = [System.Collections.Generic.List[string]]::new()
  foreach ($k in @('BUBBLEPLAY_TEST_PIPE_SUFFIX') + $PathKeys) {
    if (-not $Settings.ContainsKey($k) -or -not "$($Settings[$k])".Trim()) { $missing.Add("$k is not set"); continue }
    if ($k -ne 'BUBBLEPLAY_TEST_PIPE_SUFFIX' -and $k -ne 'BUBBLEPLAY_TEST_INPUT_FILE' -and -not ([IO.Path]::GetFullPath("$($Settings[$k])")).StartsWith($RunDir, [StringComparison]::OrdinalIgnoreCase)) { $missing.Add("$k does not point into the run folder") }
    if ($k -eq 'BUBBLEPLAY_TEST_INPUT_FILE' -and -not ([IO.Path]::GetFullPath("$($Settings[$k])")).StartsWith($RunDir, [StringComparison]::OrdinalIgnoreCase)) { $missing.Add("$k does not point into the run folder") }
  }
  if ($missing.Count) { throw "E2E-ABORT: isolation from the installed BubblePlay is incomplete for the $Who (stopped before anything connects): " + ($missing -join '; ') }
}

# For proving that the run stops when a setting is missing: E2E_LEAVE_OUT names settings (comma separated) the run leaves out
# of the test host's and apps' environment, as if the script had forgotten them. Unset in every normal run.
function Resolve-IsolationFault([hashtable]$Settings) {
  if (-not $env:E2E_LEAVE_OUT) { return }
  foreach ($k in ($env:E2E_LEAVE_OUT -split ',')) { $Settings.Remove($k.Trim()) }
}

# After the test host started, before any app connects: the host really serves its own pipe name (the data folders are checked by Assert-Isolation before it starts).
function Assert-IsolationLive([string]$RunDir) {
  if (-not $script:RealPc) { return }
  $sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
  $mine = "\\.\pipe\bubbleplay-devices-v1-$sid-$($script:HostPipeSuffix)"
  $problems = [System.Collections.Generic.List[string]]::new()
  if (-not ([IO.Directory]::GetFiles('\\.\pipe\') -contains $mine)) { $problems.Add("the test host does not serve the pipe $mine") }
  if ($problems.Count) { throw 'E2E-ABORT: the test host is not isolated from the installed BubblePlay (stopped before an app connects): ' + ($problems -join '; ') }
  Write-Info 'isolation checked: the test host serves its own pipe'
}
