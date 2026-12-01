# BubblePlay for Windows: first connection

This is the quickstart for an unsigned Windows/browser alpha candidate. A public download is not available yet. Set up the Rust relay ([relay setup](../relay-rs/README.md)) in Docker or on Cloudflare Workers; each new browser is approved through an ntfy notification. Docker runtime and a live desktop connection against the Rust relay remain release checks.

## Requirements

- Windows x64 with an NVIDIA GPU and its current display driver. AMD, Intel and software encoding are not supported by the demonstrated host path.
- A desktop Chromium browser for the receiver. HTTPS is required for normal internet access and browser clipboard features.
- Your own configured BubblePlay relay. The relay address and its `TOKEN` are required. In a source checkout, the relay setup guide is `relay-rs/README.md`; this packaged quickstart assumes that setup is complete.
- A visible Windows desktop or an existing compatible virtual display. The download does not install a display or mouse driver.

The Windows binaries link the C runtime statically, so no Visual C++ redistributable is needed. The host runs as the signed-in Windows user. Secure desktop capture, including lock screens and UAC prompts, needs the secure-desktop helper. The default install adds it, and `-SkipAgent` leaves it out. Live acceptance of that capture is pending.

Use infrastructure you trust: TLS protects each WebSocket connection, but the relay can inspect stream, input, clipboard and file payloads. WebRTC media uses its own encrypted transport.

## Install the candidate ZIP

Extract the complete ZIP into a folder. Keep its scripts beside the three executables. Open a normal PowerShell in that folder and enter your own relay address and TOKEN:

```powershell
$relay = Read-Host 'Your relay host WebSocket URL, for example wss://bubbleplay.example.com/host-ws'
$registration = Read-Host 'Relay TOKEN' -AsSecureString
```

`TOKEN` must contain at least 32 characters and must match the relay's `TOKEN`.

Preview installation, then install without the optional elevated input helper:

```powershell
.\setup-tray.ps1 -SourceDir $PWD.Path -WorkerUrl $relay -Token $registration -SkipAgent -WhatIf
.\setup-tray.ps1 -SourceDir $PWD.Path -WorkerUrl $relay -Token $registration -SkipAgent
Remove-Variable registration
```

`-SkipAgent` installs the normal per-user host and tray. Do not use it to downgrade an existing installation that relies on the elevated helper: it also removes an installed helper. For a new installation that needs input in elevated apps, omit `-SkipAgent`; setup requests one UAC prompt for the optional input helper and any necessary legacy cleanup. This helper only injects validated Windows input; it is separate from the private Node companion.

Windows may warn about the unsigned binaries. The candidate does not bypass those warnings. Compare the ZIP's SHA256 with the published receipt before running it once a release exists.

## Connect

1. Confirm the BubblePlay tray is running on the host PC.
2. Open your relay's HTTPS address in the receiver browser.
3. Approve the browser in the ntfy notification, then create or unlock your device key ([browser viewer](browser-viewer.md)).
4. Pair this device. In the tray, open **Devices** and click **Pair device**. Scan the QR code it shows with the phone camera. Check that the 6-digit number on the phone matches the one on the PC, then approve the request on the PC.
5. Pick the PC and wait for the desktop stream.

The Files menu uploads files into the host user's `Downloads\BubblePlay`. Desktop drag/drop can pass virtual files to a compatible Windows drop target directly. Native cursor shapes and clipboard synchronization work while input is ready. Image clipboard writes may need the browser's clipboard permission or the existing clipboard retry action.

## Update

Extract a newer ZIP and run from that extracted folder:

```powershell
.\update-tray.ps1 -SourceDir $PWD.Path
```

The tray keeps the previous host for rollback. Admin input is a separate optional component; update only installs it when `-IncludeAgent` is supplied. That one UAC prompt appears first, while the old host still runs, so you can confirm it from a remote session; if it is declined or times out, nothing is changed. A candidate ZIP is not an automatic updater service.

## Remove or diagnose

Remove BubblePlay through Windows Settings > Apps, or run `uninstall-tray.ps1` from its install folder. The uninstall retains user configuration unless `-RemoveData` is explicitly supplied.

Installed executables live in `%LOCALAPPDATA%\Programs\BubblePlay`. Configuration and bounded logs live in `%LOCALAPPDATA%\BubblePlay`. Host credentials are protected with CurrentUser DPAPI. Keep raw configuration, relay secrets and unrelated desktop/file content out of bug reports.

This guide has been checked against source and a locally built package. A clean second-PC installation remains a release acceptance check.
