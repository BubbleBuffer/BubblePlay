# Roadmap

Planned, deferred and open work beyond the [release blockers](release-status.md#before-publication). Each entry has a status: proposed, planned, approved YYYY-MM-DD, in progress, open or deferred. Features that are built leave this page; the [architecture pages](architecture/README.md) describe them.

## Testing

### Live acceptance runs
Status: proposed.
Not yet run live: the 10-minute soak and stabilization list in [development.md](development.md#stabilization-acceptance), PC sound ([audio.md](architecture/audio.md)), UAC, lock screen and in-place desktop transitions ([secure-desktop.md](architecture/secure-desktop.md#in-place-desktop-transitions-on-webrtc)), and edge-hold drags across monitors ([follow-active-window.md](architecture/follow-active-window.md)). Some steps need someone at the PC, for example to raise a UAC prompt. Goal: a scripted checklist per run, with results recorded against the exact build.

## Android

### Compose UI and Game controls
Status: planned; neither part is started.
Decided 2026-10-14: the UI of the native Android app (plain Views built in code, no layouts) moves to Jetpack Compose step by step, through ComposeView interop, with the SurfaceView video path and the networking unchanged. Since then the [Flutter app](app/README.md) has been built for Android as well and streams beside the native app, with the gaps listed in [Android streaming](app/android-streaming.md). Whether the Compose move still happens is open.
Game controls: an on-screen gamepad and virtual keys with editable layouts, a key bar (Esc, Tab, Win, F-keys, modifiers), input from physical gamepads, and touch controls hidden while a physical controller is in use.

### Typing over laggy connections
Status: proposed; investigate first.
Idea from 2026-10-12: on a slow link, typed keys could be buffered and sent in chunks instead of one packet per key. Control packets are already queued in order, so first measure what goes wrong today: lost keys, reordering, or only delay. Then decide between batching key packets and sending text chunks. Applies to Android first, the browser if the same issue shows.
Idea from 2026-10-13: while keys are buffered or in flight on a slow link, show a small, unobtrusive bar at the bottom edge ("Sending 12 keys…") so the user sees the input was taken and is on its way. It hides when the queue drains and never covers the stream's centre.

### Key events in Game mode
Status: proposed; investigate what is left.
The browser, the Windows app and Android send key down and up events with scan codes for physical keys and release held keys when focus or the connection is lost. Open points: keyboard layout (scan codes follow the host's layout, so text typed into a game's chat box comes out in the host layout), clients that repeat the press while a key is held, and Android, whose soft keyboard only gives text.

## Features

### Device IDs and keys
Status: approved 2026-10-13. Built: device keys, pairing at the PC, the device list in the app, the encrypted control channel, routing by ID, the ntfy site gate, and unattended or ask-first access per device ([device-access.md](architecture/device-access.md)).
Still open: view, input and file permissions per device; remote pairing, off by default and approved at the PC or by a voucher from an already-paired device; and ID rotation, where a device vouches for its own new key. Design and decisions: [device-keys.md](architecture/device-keys.md).

### Wake-on-LAN
Status: approved 2026-10-12: a small LAN helper sends the packet. Not built; the device keys it builds on exist.
An asleep PC cannot be reached. A magic packet has to come from a device on the same LAN, because the relay and the viewer are not on it. A small helper runs on any always-on LAN box (Docker image or a single binary), stays connected to the relay with its own credential, and sends the magic packet when an authenticated viewer asks. The host registers its MAC address while awake. The helper authenticates as a paired device under device IDs and keys. Open: the viewer's wake button when the host is offline.

### Unattended access
Status: approved 2026-10-13 (option B). Not built; the next step is an NVENC-from-session-0 probe.
The host starts at Windows sign-in, so a signed-in user is required. A service-based host that works before sign-in is a larger change with its own security review. Design and decisions: [unattended-access.md](architecture/unattended-access.md).

### App focus mode
Status: approved 2026-11-21; host part built, not yet run live; clients not built.
Show one app from the PC instead of the whole desktop: the user picks it from a list, the host brings it to the front, and the client crops the existing stream to its window. No media, input or relay change. Several monitors at once are deferred, and several apps at once are rejected because they need per-window capture or a virtual display driver. Design and decisions: [app-focus-mode.md](architecture/app-focus-mode.md).

### Encoder and platform gaps
Status: open.
AMD and Intel hardware encoding has not run on a physical machine, and the UAC secure desktop in CPU mode has not been shown to work live ([encoders.md](architecture/encoders.md)). macOS and Linux hosts are not planned for the first alpha.
