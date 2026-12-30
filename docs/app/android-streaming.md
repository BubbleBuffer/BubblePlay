# Android streaming in the Flutter app

The Flutter app on Android streams the PC with its Kotlin pipeline under
`app/android/app/src/main/kotlin/de/bubblebuffer/bubbleplay/`. Video never goes through Dart: the
decoder renders into a Flutter texture and Dart only shows it.

## How it fits together

```
Dart (AppState, StreamChannel)
  | Pigeon snapshot/act/changed          | MethodChannel bubbleplay/stream
AppBackend  --StreamHost-->  StreamController  --StreamPort-->  Session (net/Session.kt)
  JSON session object          SurfaceProducer texture              VideoDecoder -> Surface
                               SurfaceHandoff                       AudioPlayer
                               StreamInput -> RemoteInput
```

- **Code layout**: the Kotlin core (`auth`, `files`, `input`, `keys`, `log`, `media`, `net`, `pcs`,
  `protocol`, `ui`) and the Flutter host classes (`flutter`) live under
  `app/android/app/src/main/kotlin/de/bubblebuffer/bubbleplay/`. The core classes name their
  resources as `de.bubblebuffer.bubbleplay.R`; `flutter/NativeResources.kt` maps them to this app's
  generated `de.bubblebuffer.bubbleplay.flutter.R`.
- **AppBackend** (`flutter/AppBackend.kt`): `Connect` opens a session through `StreamHost` with the
  unlocked key and the device label. `Disconnect`,
  `SetMode` (`setStreamMode`), `SetMonitor` (`requestMonitor`) and `SetAudio` (`setSoundMuted`) go to
  it. The `session` object of the snapshot follows the session: monitors and the selected one
  (`monitor_pending` until the host confirms, `monitor_error` on refusal), `link`
  (`Live` or `Reconnecting`), `audio_controls_available`, and
  `stats`. A terminal session error ends the session; the reason is stored on the PC
  (`PcStore.touch`) and shown on its card. Events of an older session are ignored.
  "Desktop unavailable" ends by itself (`Session.Status.recovers`): the session stays open and `link` is
  `Reconnecting` until the picture is back.
- **Approval**: while the PC asks its owner (ctl `approval` `waiting`), `AppBackend` moves the
  session aside (`session` is null) and shows `flow: {"Approval": {"pc_id", "waiting_secs", "outcome"}}`
  with `outcome` `"Waiting"`; `waiting_secs` is counted at read time. `allowed` brings the session back and
  clears the flow; `denied` ends it with `outcome` `{"Denied": {"by": "Pc"}}`, `timeout` with `"TimedOut"`.
  Cancel (`CancelFlow`) while waiting closes the session, which sends `bye`.
- **Stats**: `MainActivity` calls `AppBackend.refreshStats()` once a second while a session is open;
  it notifies Dart only when a number changed. `fps`, resolution, `bitrate_mbps`, `rtt_ms`, codec
  and `dropped` (decoder skipped frames) come from `Session.diagnostics`; `decode_ms` and
  `frame_ms` stay empty (the Android decoder does not time single frames). Monitors have no
  refresh rate or position on Android: they report 0 Hz and sit side by side.
- **Video** (`flutter/StreamController.kt`, `SurfaceHandoff.kt`): a `SurfaceProducer` from the
  engine's texture registry; its surface goes to `VideoDecoder.setSurface`. When the producer
  takes the surface away (`onSurfaceCleanup`), the decoder is detached (blocking, so the codec
  is released first); when a new one is there (`onSurfaceAvailable`) it is attached, and the
  decoder asks for a keyframe. The producer is resized to the stream size. `textureId` is null
  until the first live frame.
- **Input** (`flutter/StreamInput.kt`, `HidKeys.kt`): `pointer` events, relative to the whole video
  area, go through Kotlin `input/TouchGestures`. Trackpad: a drag moves the cursor, a tap clicks, a
  long press then drag drags, a two-finger tap right-clicks. Direct touch: a tap clicks there, a
  long press then drag drags, a long press and lift right-clicks, a drag pans the zoomed picture, a
  two-finger double tap resets the zoom. Both: two fingers scroll, a pinch zooms. A physical mouse
  points where it is in either mode. `scroll` events become wheel units (40 logical px per notch).
  `key` events map the USB HID usage to the DOM code `KeyMap` uses. The input path is
  `input/RemoteInput`.
- **Cursor, zoom and settings** (`flutter/PointerRouter.kt`, `MethodChannel` `bubbleplay/pointer`):
  `StreamInput` owns the zoom and pan (Kotlin `input/Viewport`, 1x to 4x) and the cursor, which runs
  ahead of the PC and settles on the PC's position (`CursorReconciler`). It sends Dart a `view`
  whenever one of them changes. `session/pointer_surface.dart` puts the picture and the cursor there
  and shows the zoom chip; it decides nothing. The cursor glyphs are redrawn in
  `session/cursor_shape.dart`, because an Android view would lie over the session's controls. In
  trackpad mode the zoomed view follows the cursor; with direct touch no cursor is drawn. The touch
  mode is kept per PC, the pointer speed (1 to 9) and tap to click for all, in Kotlin `ui/Prefs`.
- **Typing** (`flutter/SessionKeys.kt`, `SoftKeyboard.kt`, `KeysRouter.kt`): text goes through the
  Kotlin `ui` classes (`KeyboardInputView`, `ImeReconciler`, `ImeDispatchCoordinator`).
  `SoftKeyboard` puts the invisible
  `KeyboardInputView` beside the Flutter view and gives it the focus while the keyboard is open,
  so composing text, corrections and deletion work against the PC's focused field; Flutter has no
  text field. `SessionKeys` holds the sticky modifiers that the soft keyboard, the key bar and
  hardware keys share. A key of the bar has three phases, `down`, `repeat` and `up`; Dart times
  the repeats. A modifier tapped once goes with the next key, click or drag (`SessionKeys.buttons`), so Ctrl and a tap
  select a second thing; one that is locked stays down on the PC for all of them. Leaving the app, a lost connection and the end of the session let go of everything, mouse buttons included; a click starts the
  typed text afresh.
  Paste sends a picture or file on the phone's clipboard as a file and pastes it on the PC, when the host takes
  files; anything else goes as text.
- **Clipboard** (`flutter/SessionClipboard.kt`): Kotlin `protocol/RemoteClipboard` decides when the PC's text may be
  written, which is only while the app is resumed with the window's focus. A newer copy on the phone or the end of
  the session drops it. "Copy from the PC automatically" is the `ui/Prefs` value; without it the key bar's More
  menu shows "Copy remote clipboard". Of the phone's clipboard only the time of the last change is read, except to paste.
- **Session controls** (`session/key_bar.dart`): the bar along the bottom has the keyboard, the monitors, the touch mode,
  the Keys panel (`session/keys_panel.dart`: paste, shortcuts, modifiers, keys and arrows), Files and a More menu with
  Copy, Work/Game, sound, fullscreen, Settings and Leave. There is no tab at the top; a notice there says when the
  connection is gone.
- **Files** (`flutter/SessionFiles.kt`, `SessionShare.kt`, `PhoneShare.kt`, `MethodChannel` `bubbleplay/files`): the
  transfers, their limits, names, checks and storage are the Kotlin `files` package (`files/FileTransfers.kt`,
  `protocol/FileWire.kt`). An offer is
  fetched only when the person taps Download. The phone's picker takes several files
  at once. Files picked before the host said it takes files wait for that, and
  are dropped with the session. The share sheet (`ShareActivity.kt`) ends an open session and keeps the files until
  the person picks a PC. The running upload and download are one row each in `session.files`, with `queued` for the
  files behind them. What happened to a file is a toast (`session/session_files.dart`); a finished download has Open
  and Share there and in the Files sheet. The notification permission is asked for on the first download.
- **Shortcuts**: the menu shows the Kotlin list (`input/Shortcuts.kt`), sent to Dart over `bubbleplay/keys`;
  Dart sends back the place of the picked one. Esc of a hardware keyboard goes to the PC.
- **Mouse in Game mode** (`flutter/MouseCapture.kt`, `PointerGrab.kt`): a click on the picture captures the mouse and
  is not sent; movement, wheel and buttons then go to the PC from Android's captured events, not through Dart. With
  "Capture keyboard shortcuts" on, Esc goes to the PC and holding it for a second releases the mouse; with it off Esc
  releases it at once and stays local. A touch, another window and the end of the session release it too.
  Ctrl+Alt+Shift+M switches Work and Game and is never sent. The mode is kept per PC.
- **Secure screen** (`flutter/SecurePrompt.kt`): `session.secure` as on Windows. Deny is sent once per answer and only
  while the PC offers it; the app can never approve a prompt.
- **In the background** (`flutter/BackgroundSession.kt`): picture and sound stop and come back with the app; file
  transfers carry on, under a partial wake lock while one runs or waits. The foreground service `ui/SessionService` keeps
  the session connected for as long as it takes, with a notification that has Disconnect. It follows the setting "Stay
  connected in the background" (on), also when that is switched during a session. Without it, or once Android ends it,
  the session disconnects after 5 minutes; see "Android: background" in [reconnect](../architecture/reconnect.md).
- **Pairing links** (`flutter/PairLinkActivity.kt`, `LinkInbox.kt`, `pairing/incoming_link.dart`): `bubbleplay://pair`
  links from other apps are read by Kotlin `auth/PairLink` and only fill in Add a PC; the person presses Pair. The link
  stays in memory and is not logged. It waits for the key to be unlocked, and is refused with a message while a session
  is open or a pairing is waiting.
- **Phone settings** (`flutter/PhoneSettings.kt`, `MethodChannel` `bubbleplay/settings`): "Start in full screen", "Keep
  screen on", "Stay connected in the background" and "Codec" are `ui/Prefs`, shown in the Session section of the
  session's settings and in the app's. A change acts on the running session; another codec opens it again. Full screen
  hides the system bars from Dart (`AndroidStreamChannel`).
- **Monitors** (`flutter/SessionMonitors.kt`): the default monitor is asked for once per session, after the PC's first
  list, and at once when it is picked in between. "Follow active window" is in the monitor picker when the PC can do it;
  it shows what the PC says, else the saved choice.
- **Pictures over the video** (`flutter/StreamCovers.kt`, `VideoPicture.kt`, `MethodChannel` `bubbleplay/covers`): the
  PC's preview of a monitor until its first live frame, and the last frame after a trip to the background, copied from
  the decoder's surface when the app leaves the screen. They are kept in memory only and dropped with the session.
- **Passphrase of the key** (`flutter/KeyPassphrase.kt`, `MethodChannel` `bubbleplay/key`): Settings sets, changes and
  removes it; with one, the app asks for it when it is opened. Changing or removing takes the current one. A key that has
  a passphrase is exported under it, as it is stored.
- **Removing the key** (`AppBackend.removeKey`, the same channel): in Settings, on the passphrase question and where the
  stored key cannot be opened, always behind a confirm. A stored key that cannot be opened is never replaced by itself:
  Retry reads it again, and only Remove leads to the setup of a new one. The PCs stay listed.
- **Back** closes an open menu, then asks before it leaves.
- **Audio**: `Session` creates the `AudioPlayer` itself on the first sound packet when the device has an Opus decoder.

## Not in this milestone

- No wake lock or Wi-Fi lock.
- Quality has no control on Android (`quality_controls_available` is false).

## Tests

JVM unit tests under `app/android/app/src/test/kotlin/de/bubblebuffer/bubbleplay/`: `SurfaceHandoffTest` (surface lost, available,
resize), `AppBackendStreamTest` (session actions against a fake `StreamHost`), `StreamInputTest`
(both touch modes, the cursor, zoom, letting go, key mapping, the channel routers, the HID table against `KeyMap`), `SessionKeysTest`
(modifiers, repeats, typed text, the key bar's channel), `SessionShareTest` (when the clipboard is
written, when files are sent and fetched, what the end of a session drops), `MouseCaptureTest` (Game
mode and its keys), `SessionExtrasTest` (Deny, the notification, pairing links), `SessionSettingsTest` (default monitor, following, screen
on, codec, the last frame). Run them on
linux01 with `flutter build apk --debug` in `app`, then `./gradlew :app:testDebugUnitTest` in
`app/android`.
