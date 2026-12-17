# Our own relay (relay-rs) on 127.0.0.1 with a generated token and a throwaway state directory.
# -Tap puts the recording tap (tools/tap.mjs) in front of it: the relay listens on a private port, the tap on the port the
# relay announces as its own, so the host and the apps (and the origin both sides sign) see one relay.
function Start-E2ERelay([string]$KitDir, [string]$RunDir, [string]$LogDir, [switch]$Tap) {
  $port = Get-FreePort
  $listen = $port
  if ($Tap) { do { $listen = Get-FreePort } while ($listen -eq $port) }
  $state = Join-Path $RunDir 'relay-state'
  New-Item -ItemType Directory -Force $state | Out-Null
  $token = New-RandomHex 32; $admin = New-RandomHex 32
  Add-Secret $token; Add-Secret $admin
  $cfg = [ordered]@{
    public_origin = "http://127.0.0.1:$port"; listen = "127.0.0.1:$listen"
    assets_dir = (Join-Path $KitDir 'e2e-relay\assets'); state_dir = $state
    token = $token; admin_token = $admin
  }
  $cfgPath = Join-Path $RunDir 'relay.json'
  [IO.File]::WriteAllText($cfgPath, ($cfg | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
  $exe = Join-Path $KitDir 'e2e-relay\bp-relay.exe'
  $null = Start-Tracked 'relay' $exe @('serve', '--config', $cfgPath) @{ RUST_LOG = 'info' } $LogDir $RunDir
  $tapInfo = $null
  if ($Tap) {
    $control = Get-FreePort
    $tapOut = Join-Path $LogDir 'tap'
    $node = (Get-Command node).Source
    $null = Start-Tracked 'tap' $node @((Join-Path $PSScriptRoot '..\tools\tap.mjs'), '--listen', "$port", '--target', "$listen", '--control', "$control", '--out', $tapOut) @{} $LogDir $RunDir
    $tapInfo = [pscustomobject]@{ Control = $control; Out = $tapOut; Recording = (Join-Path $tapOut 'recording.jsonl') }
    $null = Wait-Until { (Invoke-RestMethod "http://127.0.0.1:$control/status" -TimeoutSec 2) -ne $null } 30 'the tap answers on its control port'
  }
  $null = Wait-Until { (Invoke-WebRequest "http://127.0.0.1:$port/healthz" -UseBasicParsing -TimeoutSec 2).StatusCode -eq 200 } 30 'the relay answers /healthz'
  Write-Info "relay up at http://127.0.0.1:$port$(if ($Tap) { " (through the recording tap, relay on $listen)" })"
  [pscustomobject]@{ Port = $port; Origin = "http://127.0.0.1:$port"; Token = $token; Tap = $tapInfo }
}

function Test-RelayPresence($Relay, [string]$PcId) {
  $r = Invoke-RestMethod "$($Relay.Origin)/presence?ids=$PcId" -TimeoutSec 5
  [bool]$r.$PcId
}
