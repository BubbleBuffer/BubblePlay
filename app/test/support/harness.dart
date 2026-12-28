import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:bb_files/testing.dart';
import 'package:bb_ui/bb_ui.dart' show Button, ButtonTone, EdgeTab, KeyLatch;
import 'package:bubbleplay_app/src/app.dart';
import 'package:bubbleplay_app/src/app_controller.dart';
import 'package:bubbleplay_app/src/key_passphrase.dart';
import 'package:bubbleplay_app/src/last_used_store.dart';
import 'package:bubbleplay_app/src/backend/fake_channel.dart';
import 'package:bubbleplay_app/src/devices/devices_controller.dart';
import 'package:bubbleplay_app/src/feedback/feedback_controller.dart';
import 'package:bubbleplay_app/src/pairing/incoming_link.dart';
import 'package:bubbleplay_app/src/session/monitor_previews.dart';
import 'package:bubbleplay_app/src/session/phone_settings.dart';
import 'package:bubbleplay_app/src/session/session_files.dart';
import 'package:bubbleplay_app/src/session/session_keys.dart';
import 'package:bubbleplay_app/src/session/session_pointer.dart';
import 'package:bubbleplay_app/src/session/stream_channel.dart';
import 'package:bubbleplay_app/src/session/stream_covers.dart';
import 'package:bubbleplay_app/src/update/update_channel.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

/// The generated snapshots of the shared contract, by name (see test/fixtures/contract).
Map<String, Object?> contractStates() {
  final text = File('test/fixtures/contract/states.json').readAsStringSync();
  return (jsonDecode(text) as Map).cast<String, Object?>();
}

/// One named snapshot, optionally changed by [edit] (it gets a deep copy to mutate).
Object? contractState(String name, [void Function(Map<String, Object?> state)? edit]) {
  final copy = jsonDecode(jsonEncode(contractStates()[name])) as Map<String, Object?>;
  edit?.call(copy);
  return copy;
}

/// The two widths every screen is checked at: a desktop window and a phone.
enum Screen {
  desktop(1000, 720),
  phone(390, 780);

  const Screen(this.width, this.height);

  final double width;
  final double height;
}

/// A running app over a fake core.
class TestApp {
  TestApp._(this.channel, this.controller, this.files);

  final FakeChannel channel;
  final AppController controller;
  final FakeFiles files;

  /// Decoded actions the app sent, in order.
  List<Object?> get actions => [for (final text in channel.actions) jsonDecode(text)];
}

/// Pumps the whole app at [screen] size (or [size] when given), showing [state] (a snapshot, as
/// from [contractState]).
Future<TestApp> pumpApp(
  WidgetTester tester,
  Object? state, {
  Screen screen = Screen.desktop,
  Size? size,
  Brightness brightness = Brightness.dark,
  bool windows = true,
  ValueNotifier<Brightness?>? theme,
  StreamChannel? stream,
  SessionKeys? keys,
  SessionPointer? pointer,
  SessionFiles? phoneFiles,
  IncomingLinks? links,
  PhoneSettings? phoneSettings,
  StreamCovers? covers,
  KeyPassphrase? passphrase,
  MonitorPreviewSource? previews,
  DevicesController? devices,
  UpdateChannel? updates,
  String? section,
  FeedbackServices? feedback,
  LastUsedStore? lastUsed,
}) async {
  tester.view.physicalSize = size ?? Size(screen.width, screen.height);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final channel = FakeChannel(state);
  final controller = AppController(channel, waitTick: null, lastUsed: lastUsed);
  addTearDown(controller.dispose);
  await controller.refresh();
  final files = FakeFiles();
  await tester.pumpWidget(
    BubblePlayApp(
      brightness: brightness,
      env: AppEnv(
        controller: controller,
        isWindows: windows,
        files: files,
        theme: theme,
        stream: stream ?? const NoStreamChannel(),
        // Every phone has a keyboard and the key bar; Windows has neither.
        keys: keys ?? (windows ? null : FakeSessionKeys()),
        pointer: pointer ?? (windows ? null : FakeSessionPointer()),
        phoneFiles: phoneFiles ?? (windows ? null : FakeSessionFiles()),
        links: links,
        phoneSettings: phoneSettings ?? (windows ? null : FakePhoneSettings()),
        covers: covers,
        passphrase: passphrase ?? (windows ? null : FakeKeyPassphrase()),
        previews: previews ?? const NoMonitorPreviews(),
        devices: devices,
        updates: updates,
        initialSection: section,
        feedback: feedback,
      ),
    ),
  );
  await tester.pump();
  return TestApp._(channel, controller, files);
}

/// The phone's side of typing: keeps the state and records what the key bar asks for.
class FakeSessionKeys implements SessionKeys {
  FakeSessionKeys([SessionKeysState state = const SessionKeysState()]) : state = ValueNotifier(state);

  @override
  final ValueNotifier<SessionKeysState> state;
  final List<String> calls = [];
  PasteResult paste = PasteResult.sent;

  @override
  Future<void> showKeyboard(bool show) async =>
      state.value = SessionKeysState(keyboard: show, modifiers: state.value.modifiers);

  @override
  Future<void> key(String code, KeyPhase phase) async => calls.add('$code ${phase.name}');

  @override
  Future<void> setModifier(Modifier modifier, KeyLatch latch) async => state.value = SessionKeysState(
        keyboard: state.value.keyboard,
        modifiers: {...state.value.modifiers, modifier: latch},
      );

  @override
  Future<void> releaseModifiers() async => state.value = SessionKeysState(keyboard: state.value.keyboard);

  @override
  Future<PasteResult> pasteClipboard() async => paste;

  /// The native list (`Shortcuts.kt`), as the platform sends it.
  @override
  Future<List<KeyShortcut>> shortcuts() async => [
        for (final MapEntry(:key, :value) in const {
          'Copy': 'Ctrl C', 'Paste': 'Ctrl V', 'Cut': 'Ctrl X', 'Undo': 'Ctrl Z', 'Redo': 'Ctrl Y',
          'Select all': 'Ctrl A', 'Save': 'Ctrl S', 'Find': 'Ctrl F', 'Close tab': 'Ctrl W', 'New tab': 'Ctrl T',
          'Reopen closed tab': 'Ctrl Shift T', 'Switch window': 'Alt Tab', 'Close window': 'Alt F4',
          'Start menu': 'Win', 'Show desktop': 'Win D', 'Task Manager': 'Ctrl Shift Esc', 'Escape': 'Esc',
          'Tab': 'Tab', 'Enter': 'Enter',
        }.entries)
          KeyShortcut(key, value.split(' ')),
      ];

  @override
  Future<void> shortcut(int index) async => calls.add('shortcut $index');
}

/// The phone's side of pointing: keeps the settings and records the areas and zoom calls.
class FakeSessionPointer implements SessionPointer {
  FakeSessionPointer([PointerView view = const PointerView()]) : view = ValueNotifier(view);

  @override
  final ValueNotifier<PointerSettings> settings = ValueNotifier(const PointerSettings());
  @override
  final ValueNotifier<PointerView> view;
  final List<Object> calls = [];

  @override
  Future<void> setMode(TouchMode mode) async => settings.value = settings.value.copyWith(mode: mode);

  @override
  Future<void> setSpeed(int speed) async => settings.value = settings.value.copyWith(speed: speed);

  @override
  Future<void> setTapToClick(bool on) async =>
      settings.value = settings.value.copyWith(tapToClick: on);

  @override
  Future<void> setArea(Size size) async => calls.add(size);

  @override
  Future<void> zoomBy(double factor) async => calls.add('zoom $factor');

  @override
  Future<void> resetZoom() async => calls.add('reset');
}

/// Links other apps open: a test [open]s one.
class FakeIncomingLinks implements IncomingLinks {
  FakeIncomingLinks([this.waiting]);

  final _arrived = StreamController<void>.broadcast(sync: true);
  IncomingLink? waiting;

  void open(IncomingLink link) {
    waiting = link;
    _arrived.add(null);
  }

  @override
  Stream<void> get arrived => _arrived.stream;

  @override
  Future<IncomingLink?> take() async {
    final link = waiting;
    waiting = null;
    return link;
  }
}

/// The phone's own settings: keeps them and records what reaches the platform.
class FakePhoneSettings implements PhoneSettings {
  FakePhoneSettings([PhoneSettingsState state = const PhoneSettingsState(startFullscreen: true)])
      : state = ValueNotifier(state);

  @override
  final ValueNotifier<PhoneSettingsState> state;

  /// What a codec change answers: a session reconnects.
  bool reconnects = false;

  @override
  Future<void> setStartFullscreen(bool on) async => state.value = state.value.copyWith(startFullscreen: on);

  @override
  Future<void> setKeepScreenOn(bool on) async => state.value = state.value.copyWith(keepScreenOn: on);

  @override
  Future<void> setStayConnected(bool on) async => state.value = state.value.copyWith(stayConnected: on);

  @override
  Future<bool> setCodec(StreamCodec codec) async {
    state.value = state.value.copyWith(codec: codec);
    return reconnects;
  }
}

/// Pictures over the video that a test puts there.
class FakeStreamCovers implements StreamCovers {
  @override
  final ValueNotifier<FrozenPicture?> frozen = ValueNotifier(null);
  @override
  final ValueNotifier<ImageProvider?> preview = ValueNotifier(null);
}

/// A key whose passphrase is [now]; null when it has none.
class FakeKeyPassphrase implements KeyPassphrase {
  FakeKeyPassphrase([this.now]);

  String? now;

  @override
  Future<bool> isSet() async => now != null;

  @override
  Future<String?> change({required String? current, required String? next}) async {
    if (current != now) return 'That passphrase did not open the key.';
    now = next;
    return null;
  }

  int removed = 0;

  @override
  Future<void> remove() async => removed++;
}

/// The phone's side of files: records what is asked and says what a test [say]s.
class FakeSessionFiles implements SessionFiles {
  final _notices = StreamController<FileNotice>.broadcast(sync: true);
  final List<String> calls = [];

  void say(FileNotice notice) => _notices.add(notice);

  @override
  Stream<FileNotice> get notices => _notices.stream;

  @override
  Future<void> pick() async => calls.add('pick');

  @override
  Future<void> open(int id) async => calls.add('open $id');

  @override
  Future<void> share(int id) async => calls.add('share $id');
}

/// Opens what holds the session's controls: the menu of the key bar on a phone, else the strip.
Future<void> openControls(WidgetTester tester) async {
  final more = find.byKey(const ValueKey('session-more'));
  await tester.tap(more.evaluate().isEmpty ? find.byType(EdgeTab) : more);
  await tester.pumpAndSettle();
}

/// Taps the session's control `session-<name>`, opening what holds it if it is not in sight.
Future<void> tapControl(WidgetTester tester, String name) async {
  final control = find.byKey(ValueKey('session-$name'));
  if (control.evaluate().isEmpty) await openControls(tester);
  // The bar and the strip scroll when their controls do not fit the width.
  await tester.ensureVisible(control);
  await tester.pumpAndSettle();
  await tester.tap(control);
  await tester.pumpAndSettle();
}

/// The filled accent buttons: a view has at most one.
final findAccentButtons = find.byWidgetPredicate(
  (widget) => widget is Button && widget.fill && widget.tone == ButtonTone.accent,
  description: 'accent button',
);

/// A golden scene: a snapshot, plus an optional [setUp] that drives the UI before the picture
/// (open a panel, tap a tab). [windows] forces the platform; by default desktop is Windows and
/// the phone is Android.
class Scene {
  const Scene(this.state, {this.setUp, this.windows, this.stream, this.pointer, this.phoneFiles, this.links, this.covers, this.passphrase, this.sizes = Screen.values});

  final Object? state;
  final Future<void> Function(WidgetTester tester)? setUp;
  final bool? windows;
  final StreamChannel? stream;
  final SessionPointer? pointer;
  final SessionFiles? phoneFiles;
  /// A new one per picture: a link is taken once.
  final IncomingLinks Function()? links;

  final StreamCovers? covers;
  final KeyPassphrase? passphrase;

  /// The sizes to draw it at.
  final List<Screen> sizes;
}

/// Registers one golden per size and theme for each scene of [screen]. `scenes` maps a scene
/// name to a snapshot or a [Scene]. Files land in `goldens/<screen>_<scene>_<size>_<theme>.png`
/// next to the test file and are written on the CI platform (Linux), never on a developer PC.
/// Call from a test file tagged `@Tags(['golden'])`.
void goldenScenes(String screen, Map<String, Object?> scenes) {
  for (final MapEntry(key: sceneName, value: value) in scenes.entries) {
    final scene = value is Scene ? value : Scene(value);
    for (final size in scene.sizes) {
      for (final brightness in Brightness.values) {
        final name = '${screen}_${sceneName}_${size.name}_${brightness.name}';
        testWidgets('golden $name', (tester) async {
          await pumpApp(
            tester,
            scene.state,
            screen: size,
            brightness: brightness,
            windows: scene.windows ?? size == Screen.desktop,
            stream: scene.stream,
            pointer: scene.pointer,
            phoneFiles: scene.phoneFiles,
            links: scene.links?.call(),
            covers: scene.covers,
            passphrase: scene.passphrase,
          );
          await scene.setUp?.call(tester);
          await expectLater(
            find.byType(WidgetsApp),
            matchesGoldenFile('goldens/$name.png'),
          );
        });
      }
    }
  }
}
