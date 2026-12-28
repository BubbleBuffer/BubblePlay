# Android streaming in the Flutter app

The Flutter app on Android streams the PC with the Kotlin pipeline of the native app. Video never
goes through Dart: the decoder renders into a Flutter texture and Dart only shows it.

## How it fits together

```
Dart (AppState, StreamChannel)
  | Pigeon snapshot/act/changed          | MethodChannel bubbleplay/stream
AppBackend  --StreamHost-->  StreamController  --StreamPort-->  Session (net/Session.kt)
  JSON session object          SurfaceProducer texture              VideoDecoder -> Surface
                               SurfaceHandoff                       AudioPlayer
                               StreamInput -> RemoteInput
```

- **Staging** (`app/android/app/build.gradle.kts`, task `stageNativeCore`): besides keys, auth and
  pcs, the app now compiles `net/`, `media/`, `input/` and `protocol/` from `android/` as they
  are, and of `ui/` the classes that turn typing into PC input and the stored preferences. `input/Shortcuts.kt` is left out (it needs the native app's `R`); nothing else needed
  changing in `android/`.
- **AppBackend** (`flutter/AppBackend.kt`): `Connect` opens a session through `StreamHost` with the
  unlocked key and the device label (as `StreamActivity.startSession` does). `Disconnect`,
  `SetMode` (`setStreamMode`), `SetMonitor` (`requestMonitor`) and `SetAudio` (`setSoundMuted`) go to
  it. The `session` object of the snapshot follows the session: monitors and the selected one
  (`monitor_pending` until the host confirms, `monitor_error` on refusal), `link`
  (`Live` or `Reconnecting`), the `SecureDesktop` notice, `audio_controls_available`, and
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
  area, go through the native `TouchGestures`. Trackpad: a drag moves the cursor, a tap clicks, a
  long press then drag drags, a two-finger tap right-clicks. Direct touch: a tap clicks there, a
  long press then drag drags, a long press and lift right-clicks, a drag pans the zoomed picture, a
  two-finger double tap resets the zoom. Both: two fingers scroll, a pinch zooms. A physical mouse
  points where it is in either mode. `scroll` events become wheel units (40 logical px per notch).
  `key` events map the USB HID usage to the DOM code `KeyMap` uses. The input path is `RemoteInput`,
  unchanged.
- **Cursor, zoom and settings** (`flutter/PointerRouter.kt`, `MethodChannel` `bubbleplay/pointer`):
  `StreamInput` owns the zoom and pan (the native `Viewport`, 1x to 4x) and the cursor, which runs
  ahead of the PC and settles on the PC's position (`CursorReconciler`). It sends Dart a `view`
  whenever one of them changes. `session/pointer_surface.dart` puts the picture and the cursor there
  and shows the zoom chip; it decides nothing. The glyphs of the native `CursorView` are redrawn in
  `session/cursor_shape.dart`, because an Android view would lie over the session's controls. In
  trackpad mode the zoomed view follows the cursor; with direct touch no cursor is drawn. The touch
  mode is kept per PC, the pointer speed (1 to 9) and tap to click for all, in the native `Prefs`.
- **Typing** (`flutter/SessionKeys.kt`, `SoftKeyboard.kt`, `KeysRouter.kt`): text goes through the
  native app's own classes, staged from its `ui` package. `SoftKeyboard` puts the invisible
  `KeyboardInputView` beside the Flutter view and gives it the focus while the keyboard is open,
  so composing text, corrections and deletion behave as in the native app; Flutter has no text
  field. `SessionKeys` holds the sticky modifiers that the soft keyboard, the key bar and
  hardware keys share. A key of the bar has three phases, `down`, `repeat` and `up`; Dart times
  the repeats. Leaving the app, a lost connection and the end of the session let go of everything, mouse buttons included; a click starts the
  typed text afresh.
  Paste sends a picture or file on the phone's clipboard as a file and pastes it on the PC, when the host takes
  files; anything else goes as text.
- **Clipboard** (`flutter/SessionClipboard.kt`): the native `RemoteClipboard` decides when the PC's text may be
  written, which is only while the app is resumed with the window's focus. A newer copy on the phone or the end of
  the session drops it. "Copy from the PC automatically" is the native `Prefs` value; without it the strip shows
  "Copy remote clipboard". Of the phone's clipboard only the time of the last change is read, except to paste.
- **Files** (`flutter/SessionFiles.kt`, `SessionShare.kt`, `PhoneShare.kt`, `MethodChannel` `bubbleplay/files`): the
  transfers, their limits, names, checks and storage are the native `files` package, staged unchanged. An offer is
  fetched only when the person taps Download. Files picked before the host said it takes files wait for that, and
  are dropped with the session. The share sheet (`ShareActivity.kt`) ends an open session and keeps the files until
  the person picks a PC. The running upload and download are one row each in `session.files`, with `queued` for the
  files behind them. What happened to a file is a toast (`session/session_files.dart`); a finished download has Open
  and Share there and in the Files panel. The notification permission is asked for on the first download.
- **Audio**: `Session` creates the `AudioPlayer` itself when the host streams sound.

## Not in this milestone

- No foreground service, wake lock or Wi-Fi lock. In the background the session stops media at
  once and disconnects after 5 minutes; see "Background" in
  [reconnect](../architecture/reconnect.md).
- No follow-window or shortcut list, and no
  capture of a physical mouse for games.
- Quality has no control on Android (`quality_controls_available` is false).

## Tests

JVM unit tests under `app/android/app/src/test`: `SurfaceHandoffTest` (surface lost, available,
resize), `AppBackendStreamTest` (session actions against a fake `StreamHost`), `StreamInputTest`
(both touch modes, the cursor, zoom, letting go, key mapping, the channel routers, the HID table against `KeyMap`), `SessionKeysTest`
(modifiers, repeats, typed text, the key bar's channel), `SessionShareTest` (when the clipboard is
written, when files are sent and fetched, what the end of a session drops). Run them on
linux01 with `flutter build apk --debug` in `app`, then `./gradlew :app:testDebugUnitTest` in
`app/android`.
