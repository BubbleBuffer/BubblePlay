# BubblePlay documentation

Start with a relay setup guide, then install the native Windows host. BubblePlay is alpha software; no public release has been published yet ([release status](release-status.md)).

- [Windows quickstart](windows-quickstart.md) — relay token, installation, pairing and first connection, update and removal.
- [Installer and updates](installer-and-updates.md) — the one-file installer, one-click updates, what they trust, and how a release is made.
- [Relay setup](../relay-rs/README.md) — the Rust relay: Docker image, Cloudflare Worker, configuration and ntfy approval.
- [Browser viewer](browser-viewer.md) — the site gate, device keys, pairing a PC and the paired-PC list in the browser.
- [Security and privacy](security-and-privacy.md) — authentication, relay visibility and platform boundaries.
- [Development](development.md) — contributor setup, repository map, builds and checks.
- [Architecture](architecture/README.md) — runtime components, transports and shared fixtures.
- [PC sound](architecture/audio.md) — host capture, Opus, WebRTC/WSS audio and the tray setting.
- [File transfer](architecture/file-transfer.md), [monitor following](architecture/follow-active-window.md) and [session UI](architecture/session-ui.md) — current feature behavior and contracts.
- [Secure desktop](architecture/secure-desktop.md) — UAC prompts and lock screen; [in-place desktop transitions on WebRTC](architecture/secure-desktop.md#in-place-desktop-transitions-on-webrtc).
- [Unattended access](architecture/unattended-access.md) — remote access before sign-in (pre-login service and restricted logon host); approved 2026-10-13, not built.
- [App focus mode](architecture/app-focus-mode.md) — show one app from the PC instead of the whole desktop, picked from a list; host part built, clients not.
- [Device access](architecture/device-access.md) — per paired device: unattended, or ask first with a popup on the PC.
- [Device IDs and keys](architecture/device-keys.md) — per-device key files and IDs, pairing, routing by ID, trusted-device list in the tray, ntfy site gate.
- [Relay end-to-end encryption](architecture/relay-e2ee.md) — sealing picture, sound and file bytes on the relay's media and file sockets, used when both sides support it.
- [Third-party notices](THIRD-PARTY-NOTICES.md) — locked Windows dependencies and retained license texts.
- [Release status](release-status.md) — available evidence, alpha limits and acceptance still required.
- [Roadmap](roadmap.md) — planned and deferred work beyond the release blockers, with status per entry.
- [Flutter app](app/README.md) — the one Windows and Android app: architecture, JSON contract, screens, tests and builds.
- [End-to-end tests](../e2e/README.md) — real relay, host and app on one Windows machine, driven like a user; how to run them and add a journey.
- [Native Android app](../android/README.md) — the Kotlin client: setup and validation scope.

Docker runs the relay and browser site; Windows capture and encoding stay native. CI builds the container and streams from the real host through the relay on one test machine; setup by an independent operator and a stream over a real network remain [release acceptance checks](release-status.md#before-publication).
