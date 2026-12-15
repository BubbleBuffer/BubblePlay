# The real host (bubbleplay-host serve) with its own data folder and a generated device key.
function Start-E2EHost([string]$KitDir, [string]$RunDir, [string]$LogDir, $Relay, [string]$KeyLabel = 'e2e host', $Identity = $null, [int]$PairWindowSeconds = 0, [string]$Name = 'host') {
  $data = Join-Path $RunDir 'host-data'
  New-Item -ItemType Directory -Force $data | Out-Null
  # A restart passes the identity of the first start back in, so the PC keeps its ID and its paired devices.
  if (-not $Identity) {
    $keyJson = & node (Join-Path $PSScriptRoot '..\tools\make-key.mjs') $KeyLabel
    if ($LASTEXITCODE -ne 0 -or -not $keyJson) { throw 'could not generate the host key' }
    $keyObj = $keyJson | ConvertFrom-Json
    Add-Secret $keyObj.private
  } else { $keyJson = $Identity.KeyJson; $keyObj = $Identity.Key }
  $exe = Join-Path $KitDir 'e2e-host\bubbleplay-host.exe'
  $envv = @{
    LOCALAPPDATA = $data; BUBBLEPLAY_DEVICE_KEY = $keyJson; BUBBLEPLAY_TOKEN = $Relay.Token
    BUBBLEPLAY_LOG_DIR = (Join-Path $LogDir 'host-jsonl'); RUST_LOG = 'info'
  }
  $envv.BUBBLEPLAY_TEST_INPUT_FILE = (Join-Path $RunDir 'host-input.jsonl')
  if ($PairWindowSeconds -gt 0) { $envv.BUBBLEPLAY_TEST_PAIR_WINDOW_S = "$PairWindowSeconds" }
  $argv = @('--mode', 'serve', '--worker', "ws://127.0.0.1:$($Relay.Port)/host-ws", '--token', $Relay.Token, '--encoder', 'mf-sw', '--no-audio')
  $null = Start-Tracked $Name $exe $argv $envv $LogDir $RunDir
  [pscustomobject]@{ PcId = $keyObj.id; Data = $data; Key = $keyObj; KeyJson = $keyJson }
}
