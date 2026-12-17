# Our own relay (relay-rs) on 127.0.0.1 with a generated token and a throwaway state directory.
# -Tap puts the recording tap (tools/tap.mjs) in front of it: the relay listens on a private port, the tap on the port the
# relay announces as its own, so the host and the apps (and the origin both sides sign) see one relay.
# The web viewer the relay serves: the kit's own copy of worker/public, or (run.ps1 -Suite web -Variant oldviewer) the alpha.4 one.
$script:RelayAssets = 'e2e-relay\assets'
# Only the alpha.4 viewer of the web suite (run.ps1 -Suite web -Variant oldviewer) is served patched. That frozen copy asks for a hardware H.264 decoder
# (prefer-hardware) and has no software fallback; a runner without a GPU answers "Unsupported configuration", the viewer never presents a picture and keeps
# recycling its connection. The bug is fixed in the current viewer and is not what that case tests, so the old copy is served with that one word
# changed to no-preference. The current viewer is always served unmodified.
$script:RelayPatchDecoder = $false
function Start-E2ERelay([string]$KitDir, [string]$RunDir, [string]$LogDir, [switch]$Tap) {
  $port = Get-FreePort
  $listen = $port
  if ($Tap) { do { $listen = Get-FreePort } while ($listen -eq $port) }
  $state = Join-Path $RunDir 'relay-state'
  New-Item -ItemType Directory -Force $state | Out-Null
  $token = New-RandomHex 32; $admin = New-RandomHex 32
  Add-Secret $token; Add-Secret $admin
  $assets = Join-Path $KitDir $script:RelayAssets
  if ($script:RelayPatchDecoder) {
    $copy = Join-Path $RunDir 'viewer-assets'
    Copy-Item $assets $copy -Recurse -Force
    $patched = 0
    foreach ($f in Get-ChildItem $copy -Recurse -Filter *.js) {
      $text = [IO.File]::ReadAllText($f.FullName)
      if ($text.Contains('prefer-hardware')) { [IO.File]::WriteAllText($f.FullName, $text.Replace('prefer-hardware', 'no-preference'), [Text.UTF8Encoding]::new($false)); $patched++ }
    }
    Write-Info "alpha.4 viewer served from a copy with the hardware decoder preference lifted ($patched files)"
    $assets = $copy
  }
  $cfg = [ordered]@{
    public_origin = "http://127.0.0.1:$port"; listen = "127.0.0.1:$listen"
    assets_dir = $assets; state_dir = $state
    token = $token; admin_token = $admin
  }
  # A browser needs the relay's site gate cookie (there is no ntfy here to approve a visit): one random cookie, handed to the relay as its
  # hash in gate.json (the format the relay itself writes) and to the browser by the web suite. Native clients send no Origin and are not gated.
  $gateCookie = New-RandomHex 32
  Add-Secret $gateCookie
  $gateHash = [Convert]::ToBase64String([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($gateCookie))).TrimEnd('=').Replace('+', '-').Replace('/', '_')
  $gateJson = @{ version = 1; cookies = @(@{ hash = $gateHash; expires_ms = ([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() + 86400000) }) } | ConvertTo-Json -Depth 5 -Compress
  [IO.File]::WriteAllText((Join-Path $state 'gate.json'), $gateJson, [Text.UTF8Encoding]::new($false))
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
  [pscustomobject]@{ Port = $port; Origin = "http://127.0.0.1:$port"; Token = $token; Tap = $tapInfo; GateCookie = $gateCookie }
}

function Test-RelayPresence($Relay, [string]$PcId) {
  $r = Invoke-RestMethod "$($Relay.Origin)/presence?ids=$PcId" -TimeoutSec 5
  [bool]$r.$PcId
}
