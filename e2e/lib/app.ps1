# The real Flutter app (profile build with bb_agent), started the way bb-ui's launcher does and driven with bb.
# The real Flutter app (profile build with bb_agent), started the way bb-ui's launcher does and driven with bb.
# Several instances can run at once, each with its own data folder (its own key and PC list); Use-App picks the one
# the bb commands go to. An instance started with -NoHost cannot see the host's Devices pipe (the test hook of the app
# core), so it acts as a viewer on another PC and shows none of this machine's host dialogs.
$script:AppKit = 'e2e-app'   # run.ps1 -Variant oldapp points it at the alpha.4 build
$script:BbExe = $null
$script:BbInfo = $null
$script:Apps = @{}

function Start-E2EApp([string]$KitDir, [string]$RunDir, [string]$LogDir, [string]$Name = 'app', [switch]$NoHost, [ValidateSet('min', 'noactivate')][string]$Mode = 'noactivate', [hashtable]$ExtraEnv = @{}) {
  # An instance still running under this name is closed first; its data folder stays (a reopened app keeps its key and PCs).
  if ($script:Apps.ContainsKey($Name)) { Stop-E2EApp $Name }
  $tools = Join-Path $KitDir "$script:AppKit\tools"
  $script:BbExe = Join-Path $tools 'bb.exe'
  $info = Join-Path $RunDir "$Name-bb-agent.json"
  Remove-Item $info -ErrorAction SilentlyContinue
  $data = Join-Path $RunDir "$Name-data"
  New-Item -ItemType Directory -Force $data | Out-Null
  $exe = Join-Path $KitDir "$script:AppKit\app\bubbleplay_app.exe"
  if (-not (Test-Path $exe)) { $exe = (Get-ChildItem (Join-Path $KitDir "$script:AppKit\app") -Filter *.exe | Where-Object Name -notlike 'vc*' | Select-Object -First 1).FullName }
  $vars = @{ LOCALAPPDATA = $data; BUBBLEPLAY_SOFT_DECODE = '1' }
  $vars.BUBBLEPLAY_TEST_PIPE_SUFFIX = if ($NoHost) { $Name } else { $script:HostPipeSuffix }
  foreach ($k in $ExtraEnv.Keys) { $vars[$k] = $ExtraEnv[$k] }
  Resolve-IsolationFault $vars
  if ($script:RealPc) { Assert-Isolation $vars @('LOCALAPPDATA') $RunDir "test app '$Name'" }
  $saved = @{}
  foreach ($kv in $vars.GetEnumerator()) {
    $saved[$kv.Key] = [Environment]::GetEnvironmentVariable($kv.Key, 'Process')
    [Environment]::SetEnvironmentVariable($kv.Key, $kv.Value, 'Process')
  }
  # (Starting a window may move focus or the pointer by itself: that is the run's own doing, not a person's.)
  try { Invoke-Input { $script:Launched = & (Join-Path $tools 'launch_windows.ps1') -Exe $exe -Info $info -Mode $Mode }; $procId = $script:Launched }
  finally {
    # A variable the test did not have before is removed. (Setting it to $null left an empty one behind, which a later
    # app instance read as a pipe suffix and so looked for a pipe that does not exist.)
    foreach ($k in $saved.Keys) { if ($null -eq $saved[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { [Environment]::SetEnvironmentVariable($k, $saved[$k], 'Process') } }
  }
  $procId = [int](@($procId)[-1])
  Track-Pid $Name $procId
  Write-Info "started $Name (pid $procId)"
  $script:Apps[$Name] = [pscustomobject]@{ Name = $Name; Info = $info; Data = $data; Pid = $procId }
  Use-App $Name
  $null = Wait-Until { (Test-Path $info) -and ((Get-Content $info -Raw) -match 'token') } 60 'the app writes its bb_agent info file'
  $null = Wait-Until { (Invoke-Bb @('wait', '--idle', '--timeout', '5000') -AllowFail).Code -eq 0 } 60 'the app is idle'
  $script:Apps[$Name]
}

function Use-App([string]$Name) { $script:BbInfo = $script:Apps[$Name].Info }

function Stop-E2EApp([string]$Name) { Stop-Tracked $Name }

# Closes the app's window the way a user does (not by ending the process); the app must exit by itself.
function Close-E2EApp([string]$Name) {
  $p = Get-Process -Id $script:Apps[$Name].Pid -ErrorAction SilentlyContinue
  if ($p) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(15000)) { throw "$Name did not exit after its window was closed" } }
  Stop-Tracked $Name
}

# Runs one bb command. Returns @{ Code; Text }; throws on a non-zero exit unless -AllowFail.
function Invoke-Bb([string[]]$BbArgs, [switch]$AllowFail) {
  $out = & $script:BbExe --info $script:BbInfo @BbArgs 2>&1 | ForEach-Object { "$_" }
  $code = $LASTEXITCODE
  $text = ($out -join "`n")
  if ($code -ne 0 -and -not $AllowFail) { throw "bb $($BbArgs -join ' ') failed ($code): $text" }
  [pscustomobject]@{ Code = $code; Text = $text }
}

# Runs a journey file after replacing {{NAME}} with the values given. Screenshots and the report go to the out folder.
$script:JourneyRuns = 0
function Invoke-Journey([string]$File, [hashtable]$Vars = @{}, [string]$OutDir = $script:Out, [int]$ExpectTimeoutMs = 8000) {
  $script:JourneyRuns++
  $name = '{0:D3}-{1}' -f $script:JourneyRuns, [IO.Path]::GetFileNameWithoutExtension($File)
  $text = [IO.File]::ReadAllText($File).Replace("`r`n", "`n")
  foreach ($k in $Vars.Keys) { $text = $text.Replace("{{$k}}", [string]$Vars[$k]) }
  $run = Join-Path $OutDir 'journeys-run'
  New-Item -ItemType Directory -Force $run | Out-Null
  $runFile = Join-Path $run "$name.yaml"
  [IO.File]::WriteAllText($runFile, $text, [Text.UTF8Encoding]::new($false))
  Write-Info "journey $name"
  $r = Invoke-Bb @('journey', $runFile, '--expect-timeout', "$ExpectTimeoutMs", '--report', (Join-Path $OutDir "journeys\$name.report.json")) -AllowFail
  Write-Host $r.Text
  if ($r.Code -ne 0) {
    Save-AppState "$name-failed" $OutDir
    throw "journey $name failed (exit $($r.Code))"
  }
}

function Save-AppState([string]$Label, [string]$OutDir) {
  $dir = Join-Path $OutDir 'state'
  New-Item -ItemType Directory -Force $dir | Out-Null
  foreach ($c in @(@('tree', "$Label.tree.txt"), @('errors', "$Label.errors.txt"))) {
    $r = Invoke-Bb @($c[0]) -AllowFail
    [IO.File]::WriteAllText((Join-Path $dir $c[1]), $r.Text)
  }
  $null = Invoke-Bb @('shot', (Join-Path $dir "$Label.png")) -AllowFail
}

# The tree as objects: one per line of `bb tree` ([id] role #identifier "label" @x,y WxH flags intent=Name).
function Get-BbNodes([string]$Bb = 'tree') {
  $r = Invoke-Bb @($Bb)
  $nodes = foreach ($line in ($r.Text -split "`n")) {
    if ($line -match '^\s*\[(\d+)\]\s+(\S+)\s*(?:#(\S+))?\s*(?:"((?:[^"\\]|\\.)*)")?\s*(?:value="((?:[^"\\]|\\.)*)")?\s*@(-?\d+),(-?\d+)\s+(\d+)x(\d+)(.*)$') {
      [pscustomobject]@{ Id = [int]$Matches[1]; Role = $Matches[2]; Ident = $Matches[3]; Label = $Matches[4]
        Value = $Matches[5]; X = [int]$Matches[6]; Y = [int]$Matches[7]; W = [int]$Matches[8]; H = [int]$Matches[9]; Rest = $Matches[10].Trim() }
    }
  }
  @($nodes)
}

function Find-BbNode([string]$Label, [string]$Ident) {
  @(Get-BbNodes | Where-Object { (-not $Label -or $_.Label -eq $Label) -and (-not $Ident -or $_.Ident -eq $Ident) })
}

function Test-BbText([string]$Label) { @(Find-BbNode $Label).Count -gt 0 }

function Wait-BbText([string]$Label, [int]$TimeoutSec = 15) {
  $null = Wait-Until { Test-BbText $Label } $TimeoutSec "the app shows '$Label'"
}
