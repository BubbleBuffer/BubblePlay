# BubblePlay for Windows: first connection

This is the quickstart for the Windows host and the browser viewer. A public download is not available yet. Set up the Rust relay ([relay setup](../relay-rs/README.md)) in Docker or on Cloudflare Workers; each new browser is approved through an ntfy notification. What is still unproven is listed in [release status](release-status.md).

## Requirements

- Windows x64. An NVIDIA GPU with its current display driver is the tested hardware path. AMD and Intel hardware encoding is experimental and untested; without a usable hardware encoder the host encodes in software.
- A desktop Chromium browser for the receiver, or the BubblePlay app on another Windows PC. HTTPS is required for normal internet access and browser clipboard features.
- Your own configured BubblePlay relay. The relay address and its `TOKEN` are required. In a source checkout, the relay setup guide is `relay-rs/README.md`; this packaged quickstart assumes that setup is complete.
- A visible Windows desktop or an existing compatible virtual display. The download does not install a display or mouse driver.

The Windows binaries link the C runtime statically, so no Visual C++ redistributable is needed. The host runs as the signed-in Windows user. Secure desktop capture, including lock screens and UAC prompts, needs the secure-desktop helper. An Admin mode install adds it; a per-user install and `-SkipAgent` leave it out. Live acceptance of that capture is pending.

Use infrastructure you trust: TLS protects each WebSocket connection, and input and clipboard are sealed end to end. Picture, sound and files are sealed too when both the PC and the viewer support it; with an older host or viewer the relay can read them, including file names ([relay end-to-end encryption](architecture/relay-e2ee.md)). WebRTC media uses its own encrypted transport.

## Install with the installer

When a release offers `BubblePlay-Setup-<version>.exe`, run it instead of the steps below: see [Installer and updates](installer-and-updates.md). The installer installs for the current user with no administrator prompt; its "Admin mode" choice is the protected install the steps below describe. The ZIP route stays supported and is the protected install unless you pass `-PerUser` to `setup-tray.ps1`.

## Install the candidate ZIP

Extract the complete ZIP into a new folder inside your own user folder (for example under Downloads), keeping all executables, scripts and runtime assets together. Setup refuses a folder that other users can write (a new folder directly under `C:\`, a second drive's root, a USB stick formatted FAT or exFAT, a network share) and tells you which one. Open a normal PowerShell as the desktop user in that folder and enter your own relay address and TOKEN:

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

Setup requests one UAC prompt to install all shipped executables, scripts and runtime assets under `%ProgramFiles%\BubblePlay`; the privileged helpers remain in its `agent` subfolder. Configuration, user data, autostart registration and receipts are written by the original unelevated desktop user under `%LOCALAPPDATA%\BubblePlay` or HKCU. The package includes the Devices app (`bubbleplay_app.exe` with its runtime DLLs and `data` folder), which setup installs beside the tray. Setup also registers the logon task `\BubblePlay\TrayAtLogon`, which starts the tray when you sign in; the HKCU Run entry stays as a second start path and a second tray exits quietly. Approve UAC using the same account, and start setup from the newly extracted release you chose to install.

The setup package you choose to run is the trust root. Setup copies it into a private folder under `%LOCALAPPDATA%\BubblePlay` that only you, SYSTEM and the administrators can write, checks every file against `release-manifest.json` (a package without it is refused), and runs the elevated step from that copy, so a swap during the UAC prompt by another user does not reach the install. That does not stop code already running as your own user: it can still change files you own, and the client image check does not stop code injected into the tray by the same user. With Admin mode on, such code can still send elevated and secure-desktop input; with Admin mode off it has only your user's rights. Keep Admin mode off unless you need it. Tray repair and uninstall use only the protected Program Files copy.

`-SkipAgent` leaves out the optional privileged helpers. Do not use it to downgrade an existing installation that relies on them: it also removes installed helpers. For secure desktop capture or input in elevated apps, omit `-SkipAgent`. The input helper only injects validated Windows input; it is separate from the private Node companion. When migrating an older `%LOCALAPPDATA%\Programs\BubblePlay` installation, setup verifies the protected machine copy before removing the old program files; it retains the user's data.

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

The updater uses the new release's setup script and requests one UAC prompt for the protected machine files, while user settings and receipts remain unelevated. The prompt appears first, while the old host still runs, so you can confirm it from a remote session; if it is declined or times out, nothing is changed. Existing installs retain their autostart preference; only a fresh install enables it by default. Full updates refresh both privileged helpers; `-IncludeAgent` remains accepted for compatibility.

Updates have no automatic rollback: the unelevated tray cannot replace Program Files binaries. Setup replaces the files one by one. If a step fails, it puts the old files back and says so; if a file cannot be put back, it tries all the others, reports which one failed, and leaves `install-incomplete.json` in `%ProgramFiles%\BubblePlay`. While that file exists the tray, the admin agent and the secure helper do not start (the log says why); run setup again from a release package to finish, which removes it. The file is also left when a step after the file swap, such as installing the agent, fails. To restore an older version, run setup from that trusted release. Tray helper repair can only use the setup source already protected under Program Files; if that source is unavailable or untrusted, extract a new release and run its `setup-tray.ps1`. A candidate ZIP is not an automatic updater service.

## Remove or diagnose

Remove BubblePlay through Windows Settings > Apps, or run `uninstall-tray.ps1` from its install folder. The uninstall retains user configuration unless `-RemoveData` is explicitly supplied.

`bubbleplay_tray.exe --quit` requests shutdown without waiting for the tray to finish. Setup limits its quit command to 10 seconds and can then stop a remaining tray only after matching its exact installed executable path.

Installed executables, scripts and runtime assets live in `%ProgramFiles%\BubblePlay`, with privileged helpers in `agent`. Configuration, bounded logs and receipts live in `%LOCALAPPDATA%\BubblePlay`. Host credentials use CurrentUser DPAPI with fixed BubblePlay application entropy; valid legacy blobs migrate on their next successful load. Keep raw configuration, relay secrets and unrelated desktop/file content out of bug reports.

A clean second-PC installation and update of the protected Program Files layout remain release acceptance checks.
