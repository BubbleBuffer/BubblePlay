# Runs the host in the interactive desktop session. Reads C:\bp-lab\lab.json:
#   { "worker": "ws://127.0.0.1:<port>", "token": "...", "deviceKey": "<plain key JSON>", "args": ["--encoder","mf-sw"] }
$cfg = Get-Content 'C:\bp-lab\lab.json' -Raw | ConvertFrom-Json
$env:BUBBLEPLAY_TOKEN = $cfg.token
$env:BUBBLEPLAY_DEVICE_KEY = $cfg.deviceKey
$env:BUBBLEPLAY_DOWNLOADS_DIR = 'C:\bp-lab\received'
$env:RUST_LOG = 'info'
New-Item -ItemType Directory -Force 'C:\bp-lab\received' | Out-Null
$argv = @('--mode', 'serve', '--worker', $cfg.worker) + @($cfg.args)
$p = Start-Process 'C:\bp-lab\pkg\bubbleplay-host.exe' -ArgumentList $argv -RedirectStandardOutput 'C:\bp-lab\host.out' -RedirectStandardError 'C:\bp-lab\host.err' -PassThru -WindowStyle Hidden -Wait
"exit=$($p.ExitCode)" | Out-File 'C:\bp-lab\host.exit' -Encoding ascii
