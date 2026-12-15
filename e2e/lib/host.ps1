# The real host (bubbleplay-host serve) with its own data folder and a generated device key.
function Start-E2EHost([string]$KitDir, [string]$RunDir, [string]$LogDir, $Relay, [string]$KeyLabel = 'e2e host') {
  $data = Join-Path $RunDir 'host-data'
  New-Item -ItemType Directory -Force $data | Out-Null
  $keyJson = & node (Join-Path $PSScriptRoot '..\tools\make-key.mjs') $KeyLabel
  if ($LASTEXITCODE -ne 0 -or -not $keyJson) { throw 'could not generate the host key' }
  $keyObj = $keyJson | ConvertFrom-Json
  Add-Secret $keyObj.private
  $exe = Join-Path $KitDir 'e2e-host\bubbleplay-host.exe'
  $envv = @{
    LOCALAPPDATA = $data; BUBBLEPLAY_DEVICE_KEY = $keyJson; BUBBLEPLAY_TOKEN = $Relay.Token
    BUBBLEPLAY_LOG_DIR = (Join-Path $LogDir 'host-jsonl'); RUST_LOG = 'info'
  }
  $argv = @('--mode', 'serve', '--worker', "ws://127.0.0.1:$($Relay.Port)/host-ws", '--token', $Relay.Token, '--encoder', 'mf-sw', '--no-audio')
  $null = Start-Tracked 'host' $exe $argv $envv $LogDir $RunDir
  [pscustomobject]@{ PcId = $keyObj.id; Data = $data; Key = $keyObj }
}
