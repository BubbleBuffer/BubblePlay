# BubblePlay app (Flutter)

One Flutter app in `app/` for Windows and Android, built on [bb-ui](https://github.com/BubbleBuffer/bb-ui) 0.15 (git dependency, pinned by release tag, no Material; tokens only, enforced by the `bb_lints` analyzer plugin, see [bb-ui-api.md](bb-ui-api.md)). Milestone 1 is every screen except streaming, working against the real backends on both platforms. Milestone 3 adds the Windows "This PC" screen, which shows the host's Devices UI over a named pipe. Streaming is milestone 2. The egui client in `client-win/`, the old Win32 Devices window and the Android View UI are still in the repo and are removed in a later step.

## What is in milestone 1

- Main screen (mockup: [app-home-rework-mockup.html](../design/app-home-rework-mockup.html)). Left: "Connect to another PC", Your PCs with Connect (the accent on the PC a session last really connected to, kept in `last-used-pc` beside the app's other data (`LastUsedStore`) and dropped when that PC leaves the list; else the first one ever connected, else the first) and a more menu (Rename, Forget, each with its confirmation), and Add a PC (the accent when there are no PCs). On Windows the right pane is "This PC" (see [This PC](#this-pc-milestone-3-windows)); a window narrower than 1000 px stacks it under the list. Android has only the left side and its rows connect on tap. Settings (which shows this device's ID) is the one footer button.
- Add a PC: a pairing link (paste it, or the Paste button) fills the PC ID, one-time code and relay, which stay editable; or type the three by hand. The relay is prefilled from the last used PC and accepts `relay.example`, `https://relay.example` and `wss://relay.example/host-ws`; `app/lib/src/pairing/relay_address.dart` turns them into the one `https://host[:port]` origin the core uses and refuses plain http except for localhost, 127.0.0.1 and ::1, as the cores do. The link formats are `bubbleplay://pair?relay=&pc=&code=` (what the PC's QR code carries; secrets are in its query) and `https://relay/pair#pc=&code=` (browser form, relay is the page origin); `pairing_link.dart` reads both. Then the number comparison wait (titled Connecting until the number arrives) with every outcome.
- Key setup, unlock, export and import. A protected imported key is stored plain, behind Windows DPAPI or the Android Keystore; a protected stored key is unlocked in memory only.
- Settings (key facts, export, theme) and the empty and error states.
- Connect opens a session (placeholder in M1, real streaming since M2, see Streaming).

Not in this version, and not offered in the UI: streaming, vouching, remote pairing, key replacement.

## Architecture

Flutter owns every screen. The core behind it differs per platform but speaks one JSON contract:

```
Dart screens ──► AppController ──► AppChannel ──► Windows: flutter_rust_bridge ──► Rust AppBackend (app/rust)
                                              └─► Android: Pigeon ───────────────► Kotlin AppBackend (app/android)
```

- `AppChannel` (`app/lib/src/backend/channel.dart`) has three calls and a change stream: `snapshot()`, `act(actionJson)`, `exportKey()`, `changes`. `FrbChannel` is Windows, `PigeonChannel` Android, `FakeChannel` is for tests and goldens.
- The snapshot is the JSON of `AppState`, an action the JSON of `Action`. The Rust serde types in `client-win/src/model.rs` are the source of truth; `app/lib/src/model/` mirrors them by hand and `app/test/fixtures/contract/{states,actions}.json` is generated from the Rust side (`UPDATE_FIXTURES=1 cargo test --test contract_fixtures` in `app/rust`). Dart round-trips every fixture (`test/contract`), Kotlin checks that its JSON builders have the same fields (`StateJsonTest`), so the two cores cannot drift apart without a test failing.
- Windows: `client-win` is now a library (`bubbleplay_client`) plus the egui binary behind the default-on `egui-client` cargo feature. `app/rust` links the library without that feature and implements the `Backend` trait for real (`backend.rs`): key and PC list under `%LOCALAPPDATA%\BubblePlay\viewer`, pairing through `net::pair`. The Dart bindings in `app/lib/src/rust` are generated (`flutter_rust_bridge_codegen generate` in `app/`).
- Android: the Kotlin core (keys, auth, pcs, pairing client) stays in `android/app/src/main/java`; the Flutter module compiles those packages through a Gradle source set (`app/android/app/build.gradle.kts`) and adds `AppBackend.kt`, `StateJson.kt` and the Pigeon host API (`MainActivity.kt`). Actions run on one worker thread, so key derivation never blocks the UI; the Pigeon `act` call is async and completes when the worker has run the action, with an `action_failed` error when it threw (`ActRunner.kt`), which Dart logs and shows as a dismissable notice. The Pigeon files are generated from `app/pigeons/backend.dart`.
- Windows "This PC" runs on a second channel of its own, the host's Devices pipe, described in the next section. It does not go through `AppChannel`.

## This PC (milestone 3, Windows)

- The host serves the Devices UI of "This PC" over a per-user named pipe. The protocol is in [devices-pipe.md](devices-pipe.md).
- `app/rust/src/devices_pipe.rs` is the client. It is exposed through flutter_rust_bridge as `devices_connect`, `devices_send` and `devices_disconnect` (`app/rust/src/api.rs`). The Dart side is `app/lib/src/devices/` (`DevicesController`), and the pane is `app/lib/src/screens/this_pc_pane.dart`. It shows the PC ID and relay (copyable) and the allowed devices. "Let a device connect" opens a dialog (`this_pc_pairing.dart`) with the one-time code, the PC ID and relay, a QR code, the countdown, Copy link (the same link the QR carries) and Cancel pairing; a request to allow or deny and the end states appear in the same dialog.
- The pairing QR is drawn with the `qr` package into bb-ui's `QrFrame`.
- The tray's Devices item opens or focuses `bubbleplay_app.exe --section=this-pc` when the app is installed beside the tray. It also writes the stdin line `show-devices-app` to the host, which sends `show` to the connected pipe clients. Without the app installed, the old Win32 Devices window opens.

## Monitor previews

On a monitor switch the session screen shows the host's latest snapshot of the target monitor (`monitor-previews-v1`, [architecture/monitor-previews.md](architecture/monitor-previews.md)) scaled up over the video, then fades it out on the first live frame. On Windows the Rust client (`client-win/src/net/previews.rs`) validates and holds the pictures and `monitor_preview_take` / `media_generation` (`app/rust/src/api.rs`) hand them to `app/lib/src/session/monitor_previews_windows.dart` and the overlay `screens/monitor_preview_overlay.dart`; other platforms use `NoMonitorPreviews` here (the Android app's Kotlin core has its own implementation). No snapshot held: nothing changes.

## Screens and tests

Screens are in `app/lib/src/screens/`. Each takes the snapshot as an argument. Controls carry an Intent (bb-ui 0.12 and later): the commands the controller answers are `ActIntent(action)`, answered once in `app/lib/src/app.dart`; the rest are Intents named beside the screen that owns the state ([bb-ui-api.md](bb-ui-api.md), "Intents and Actions"). The app id on Android is `de.bubblebuffer.bubbleplay.flutter`, distinct from the existing native app.

Tests in `app/test/`:

- `contract/` — fixture round trips.
- `screens/*_test.dart` — widget tests at desktop (1000 px) and phone (390 px) that assert what is shown and which actions are sent.
- `screens/control_inventory_test.dart` — the main views checked with bb-ui's control inventory (one control per action, no look-alikes); a deliberate repeat is listed with its reason in `test/control-allowlist.txt`.
- `screens/*_golden_test.dart` (tag `golden`) — pictures per screen at both widths, dark and light. They are rendered on hosted Linux CI, never on a PC; to refresh them run the App workflow with "Update goldens" and commit the artifact.

## Build and run

- Tests: `cd app; flutter test` (`--exclude-tags golden` off CI).
- Android debug APK and Kotlin tests: the App workflow (`.github/workflows/app.yml`, runs on a hosted Ubuntu runner).
- Windows: `cd app; flutter build windows`. `app/build` is a junction to `F:\build\targets\BubblePlay-app\build` (output stays off C:). Cargokit builds the Rust core in the CMake step; the Rust target goes to the same F: area. The Rust FFI tests (`cargo test` in `app/rust`) need Windows because the key store uses DPAPI.


## Streaming (milestone 2)

Connect now streams the PC. Video never passes through Dart or the bridge: the platform decodes and renders into a native texture, Flutter shows it with a `Texture` widget.

```
Dart StreamVideo ──► StreamChannel (MethodChannel "bubbleplay/stream": textureId, videoRect, pointer, key)
   Windows: runner stream_plugin.cc ──► bubbleplay_app_core.dll (bp_stream_* C ABI) ──► client-win/src/stream StreamSession
   Android: MainActivity ──► SurfaceProducer texture ──► Kotlin Session + VideoDecoder   (docs/app/android-streaming.md)
```

- Windows: `StreamSession` (`client-win/src/stream/player.rs`, ungated, shared with the egui client's decode, ordering, stats and input modules) owns its own D3D11 device and an owner thread that decodes (Media Foundation) and draws each new frame with `VideoRenderer` into one of two alternating shared BGRA textures (`target.rs`), then `Flush`es. The runner registers a `GpuSurfaceTexture` (DXGI shared handle) whose descriptor comes from `bp_stream_front`, and marks a frame available from the core's frame callback. The two textures alternate because the engine does no synchronisation with the producer.
- Windows input is captured natively. Flutter's view is a child window of the top-level window, and Windows delivers mouse and keyboard messages to the child only, so the runner calls `bp_stream_attach` (`app/rust/src/stream_host.rs`) once the view exists: it subclasses the child (`client-win/src/input/forward.rs`) and offers its mouse, key, char, cursor and focus-loss messages to the capture as the top-level window's own. The capture consumes the ones that belong to the remote PC and passes the rest on to Flutter. The top-level `FlutterWindow::MessageHandler` still offers its messages to `bp_stream_message` (the release hotkeys, raw input, the timer that drives the capture's per-frame step). Dart reports the video rectangle in physical pixels; `pointer` and `key` are ignored on Windows. Android forwards touch and physical keys from Dart.
- The session chrome shares the window with the video and is never captured. Each piece of chrome is a `ChromeRegion` under the session's `ChromeScope` (`app/lib/src/session/chrome_regions.dart`); after any frame that moved one, the scope sends the rectangles (`chromeRects`, physical pixels) to `bp_stream_set_chrome`, and in Work mode a click, move or wheel over one stays with Flutter. In Game mode the pointer is clipped to the picture; the release chord (Ctrl+Alt+Shift+Z) hands the window back to Flutter, Ctrl+Alt+Shift+Q leaves.
- The app log (`app-win-rust-*.jsonl`) gets an info line "Capture state" whenever the capture changes (`captured`, `videoFocused`, `inputReady`, `focused`, `released`, `mode`, `reason`, `error`) and a line "Session action" for every control the session receives; no keys or typed text.
- `app/rust/src/stream_host.rs` holds the one running session. `AppBackend::connect` starts it, `Disconnect` drops it, the snapshot overlays its monitors, mode, link and stats, and a session that ends on an error becomes `Flow::Failed` or `Flow::Refused` plus a `PcProblem` on the PC. State-change notifications are throttled to about four a second.
- Tests: `client-win/tests/stream_target.rs` (a frame drawn on the session device is readable through the shared handle on a second device), `app/rust/tests/backend.rs`, `app/test/screens/stream_video_test.dart` (texture, rectangle, Android pointer and key forwarding), the Kotlin tests listed in `android-streaming.md`.

### Session screen and the web viewer

The session screen mirrors the web viewer's strip (`worker/public/index.html`, `receiver.js`): the tab carries the PC and the connection status; the strip holds, in the web order, Monitors, the pointer mode, Sound (only when there is a player to mute), Settings and, for the native app only, Leave. Settings (a panel over the video) holds Stream, Input, Display and Diagnostics (the stream metrics and Copy report). The touch-only web controls (keyboard, Keys, Arrow keys, More) are out of scope on Windows.

| Web control | Native app |
|---|---|
| Connection status | Working: the tab says Connected, Reconnecting... or Secure desktop (`connection_status.dart`) |
| Retry | Working on Windows. While the session reconnects, the strip's Retry ends the wait before the next attempt (`net/live.rs` `request_retry`, taken in `pause`). A session that ended with an error shows "Session unavailable" with Try again (a new connect, `backend.rs`) except when the PC's key changed or no decoder exists. The web viewer's "Retry stream" (first-frame retry) has no native counterpart: the native loop already re-requests the first frame and reconnects on its own |
| Secure desktop badge and notice | Working on Windows with the web viewer's wording and conditions: `desktop-state` carries `desktop`, `secureKind` (uac, lock, other) and `secureCapabilities` (view, deny, input) (`net/endpoint.rs`, `net/controls/secure.rs`); the kind is kept when a message omits it and a new kind clears the Deny state. Deny prompt shows only when the PC offers `deny`, sends `{"type":"secure-action","action":"deny"}` on the signaling socket (`net/session/drain.rs`), reads `secure-action-result`, and shows "Closing the prompt…" and, after 8 s without an answer, "no answer from the PC" as the web does. The card stays hidden until the first picture is presented, as the web hides it while the stream starts (`SecureState.starting`). Android has no kind or Deny (it keeps the single text) |
| Admin required / unavailable | Working: `input-status.reason` reaches the notice; not yet seen against a real host |
| Monitors | Working; a refresh rate is shown only when the host sends one (it does not today); with one monitor the control is inert, as on the web |
| Pointer mode | Working in the strip (Work/Game); the Settings panel does not repeat it (the kit's control inventory rejects a second control for the same action). Ctrl+Alt+Shift+M switches Work and Game from the keyboard (hook and `RegisterHotKey`, `input/hotkeys.rs`, `chords.rs`), releasing held input first |
| Sound | Working: a local mute (`control.rs`, `SetAudio`) |
| Diagnostics | Working through Settings: Show/Hide of the stream metrics and Copy report ("Copied" / "Copy unavailable"). The metrics add the bitrate the client measures from the video bytes it receives in the last second (`net/stats.rs`; no host change needed), jitter, loss and the ICE route of a WebRTC stream. The report has the web report's TRANSPORT, VIDEO, INPUT and VIEWPORT sections with the values the client has (`session/diagnostics.dart`); it holds measurements only, no keys, codes or tokens. Left out: the host-side input counters and the RAF/queue values, which a native player has no equivalent of |
| Leave (Settings, Browser access) | Native Leave button in the strip |
| Fullscreen | Working on Windows: a borderless window over its monitor, restored on the second tap and on leaving (`stream_plugin.cc`); not shown on Android |
| Zoom, Zoom reset | Working on Windows: Ctrl and the mouse wheel zoom the video from 1× to 4× in steps of 0.1 around the pointer (`session/video_zoom.dart`; the input capture hands Ctrl+wheel to the window instead of consuming it, `input/mod.rs`), and the strip then shows "N.N× · Reset" as the web chip does. The reported video rectangle follows the zoomed picture, so the pointer still maps to the right place. Sharp zoom as on the web (`net/controls/sharp.rs`, a port of `sharp-viewport.js` and `sharp-session.js`): over WSS media in Work mode, the zoom and the part in view go to Rust (`Action::SetZoomView`), which sends `media-control` `viewport` (Q16 crop, revision, reason `zoom`, at most every 100 ms, one in flight) and reads `media-view`; a transition that stalls for 1.5 s asks for a keyframe, then for the full desktop, and two failures turn it off for the session, leaving the enlarged picture. The picture is placed by its frame's generation at the crop inside the desktop's plane (`Session.crop`), and input maps the pointer over the whole desktop, never over the crop. In Work mode the view follows the PC's cursor like the web's camera, at the rate its samples arrive, one move per display frame: the core wakes the runner (`bp_stream_set_cursor_callback`) once per sample burst, only while zoomed (`followCursor`), the runner passes the newest position on the `bubbleplay/stream` channel (`cursor`), and only the picture rebuilds. State snapshots keep their 4 per second. Pinch is the web's touch zoom and is not built |
| Shortcuts (key chords) | Working on Windows: the strip's Shortcuts menu lists the web's nine desktop chords and `Action::SendShortcut` writes them as ordinary scan-code key packets (VK packets for a legacy host), presses in order, releases in reverse, only while input is ready (`net/shortcut.rs`, `net/session/drain.rs`) |
| Quality | Working on Windows: Settings, Stream, Quality (Auto, High, Balanced, Data Saver) sends the web's `media-control` `quality` message on a registered signaling socket, and the start message carries it (`net/live.rs`, `net/session/drain.rs`); saved in `viewer/settings.json`; not offered on Android |
| Follow active window | Working on Windows when the host advertises `followWindow` in `host-capabilities`: a switch under the monitor list, `media-control` `follow`, resent on every connect, the host's `monitor-list.follow` read back (`net/live.rs`) |
| Default monitor | Working on Windows: Settings, Display, Default monitor for new sessions ("Host's choice" or a monitor from the current list), applied once on the first monitor list of a connection like the web; replaces the old per-PC default, which a pick in the session no longer changes |
| Copy remote clipboard, Auto copy | Working on Windows when the host advertises `clipboard` in `input-capabilities`: the PC's text or PNG image arrives as sealed `clipboard` / `clipboard-image` chunks with the web's limits (text 1 MiB, image 8 MiB and 16 million pixels, chunks in order, a bad chunk resets). "Copy from the PC automatically" (Settings, Input, on by default) writes it to the Windows clipboard on arrival while the app is in front; otherwise the strip's "Copy remote clipboard" button writes it. The secure desktop and a lost capability drop it (`net/clipboard.rs`). Not done: sending this computer's clipboard to the PC, and clearing on a local copy; not seen on a real desktop |
| Files | Working on Windows when the host advertises `fileTransfer` 3 or more in `host-capabilities`: the strip's Files button (accent label while a transfer runs or the PC offers files) opens a panel with "Choose files…", the offer chip ("N files from PC · size", Download, hide) and one row per transfer with a progress bar, status line and Cancel or Dismiss, in the web's words and error texts. Same protocol as `file-client.js`: sealed `file-batch`, `file-batch-ack`, `file-batch-cancel`, `file-offer` and `file-request` on `/ws`, binary transfers on an on-demand `/file-ws` socket (v3 header, 64 KiB chunks, 1 MiB window, SHA-256 checked both ways, 2 GiB per file, 64 files per batch, one upload and one download at a time). Sending uses the Windows file dialog; received files go to `Downloads\BubblePlay` under a name made safe like the host's (`net/files/names.rs`), through a temporary file, never over an existing file, and are never opened. They get the Mark-of-the-Web. Files wait for remote input to be ready and pause on the secure desktop. Not done: drag and drop, paste of files, the Files caption's "Saved in Downloads\BubblePlay on the PC" line and the empty hint (no explanatory text); not seen on a real desktop |
| Keyboard lock, Scroll speed | Working on Windows: Settings, Input. Scroll speed multiplies the wheel distance with the fraction carried (`input/prefs.rs`). Keyboard lock puts the keyboard hook on in Work mode while the video has focus and the window fills its monitor, so Win and Alt+Tab go to the PC (`input/keyboard_lock.rs`); not seen on a real desktop |
| Monitor refresh rate | Absent on both sides: the host's monitor list has no refresh field (`host/src/capture.rs` `MonitorInfo`, `host/src/signaling.rs` monitor list), and the web viewer shows none |
| Device key, Browser access, Report a problem, About | Absent from the session settings; the app's own Settings screen holds the device key |
| Touch-only controls (keyboard, Keys, Arrows, More) | Out of scope on Windows |

### Measured latency

Windows, headless against `fake-wss-host` (1080p60 H.264 recording, 20 s, dev profile, software H.264 MFT because this PC has no hardware decoder; `client-win/tests/stream_latency.rs`, run with `--ignored --nocapture`): 60 fps, 1203 of 1205 frames presented, decode to present p50 0.28 ms / p95 0.42 ms, publish to readable on a second D3D11 device p50 0.4 ms / p95 0.6 ms / max 1.0 ms. That is far below one frame at 60 Hz (16.7 ms), so the Flutter texture path is kept; no fallback is needed. Not measured: the egui path (it cannot run without a visible window) and the engine's own compositing; the on-screen check needs the owner. Android SurfaceProducer versus SurfaceView is not measured yet (needs the owner's phone); the SurfaceView fallback is not built.

### Building on Windows

`app/windows/toolchain-sdk22621.cmake` pins Windows SDK 10.0.22621 (SDK 10.0.26100 lacks x64 gdi32.lib here, MSB8037). Set `CMAKE_TOOLCHAIN_FILE` to it for the first configure. If the build fails on a long path, map the worktree to a short drive (`subst W: <worktree>`) and build from `W:\app`. Keep Cargo output on F: (`CARGO_TARGET_DIR=F:\build\targets\flutter-app-core`).

## Known limits

- Hosted Windows CI is not available (budget): the Windows build and the Rust tests run on the developer PC.
- Online state comes from the relay's unauthenticated `GET /presence?ids=` (max 20 ids, per-prefix rate limit, no gate hold or ntfy). `PresenceService` (`app/lib/src/presence/`) asks on the PC list and every 30 s while it is visible and no session or enrollment is open; failures keep the last value and never show online. A PC with no relay URL stays offline. The Rust and Kotlin cores still report `online: false`; Dart overlays it.
- Android fills `RemotePc.problem` from the Kotlin core's stored resource (`StateJson.pcProblem`): key changed, not accepted (relay refused or device removed), relay unreachable; anything else is null. Windows never sets a problem yet.
- Decision 2026-10-30: the old Win32 Devices window, the egui client UI and the Android View UI stay until M2 is accepted, then are removed.
- bb-ui (since v0.7.1) has `ObscuredField`, which `app/lib/src/screens/enroll_screen.dart` uses. The `PassphraseField` stand-in is removed.
