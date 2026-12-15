# Our own relay (relay-rs) on 127.0.0.1 with a generated token and a throwaway state directory.
function Start-E2ERelay([string]$KitDir, [string]$RunDir, [string]$LogDir) {
  $port = Get-FreePort
  $state = Join-Path $RunDir 'relay-state'
  New-Item -ItemType Directory -Force $state | Out-Null
  $token = New-RandomHex 32; $admin = New-RandomHex 32
  Add-Secret $token; Add-Secret $admin
  $cfg = [ordered]@{
    public_origin = "http://127.0.0.1:$port"; listen = "127.0.0.1:$port"
    assets_dir = (Join-Path $KitDir 'e2e-relay\assets'); state_dir = $state
    token = $token; admin_token = $admin
  }
  $cfgPath = Join-Path $RunDir 'relay.json'
  [IO.File]::WriteAllText($cfgPath, ($cfg | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
  $exe = Join-Path $KitDir 'e2e-relay\bp-relay.exe'
  $null = Start-Tracked 'relay' $exe @('serve', '--config', $cfgPath) @{ RUST_LOG = 'info' } $LogDir $RunDir
  $null = Wait-Until { (Invoke-WebRequest "http://127.0.0.1:$port/healthz" -UseBasicParsing -TimeoutSec 2).StatusCode -eq 200 } 30 'the relay answers /healthz'
  Write-Info "relay up at http://127.0.0.1:$port"
  [pscustomobject]@{ Port = $port; Origin = "http://127.0.0.1:$port"; Token = $token }
}

function Test-RelayPresence($Relay, [string]$PcId) {
  $r = Invoke-RestMethod "$($Relay.Origin)/presence?ids=$PcId" -TimeoutSec 5
  [bool]$r.$PcId
}
