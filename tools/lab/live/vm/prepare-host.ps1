# Runs on the Windows test VM as the desktop user (not SYSTEM, not elevated): writes the host's
# trusted-device list the way the host reads it (CurrentUser DPAPI over the JSON), so the viewer
# is admitted without the tray's Pair device flow. Input: C:\bp-lab\trusted.json (plain JSON).
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security
$plain = [IO.File]::ReadAllBytes('C:\bp-lab\trusted.json')
$blob = [Security.Cryptography.ProtectedData]::Protect($plain, $null, 'CurrentUser')
$dir = Join-Path $env:LOCALAPPDATA 'BubblePlay'
New-Item -ItemType Directory -Force $dir | Out-Null
[IO.File]::WriteAllBytes((Join-Path $dir 'trusted-devices.json'), $blob)
Remove-Item 'C:\bp-lab\trusted.json'
"trusted-devices.json written: $($blob.Length) bytes"
