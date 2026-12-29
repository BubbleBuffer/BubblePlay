import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/session/echo.dart';
import 'package:bubbleplay_app/src/session/key_bar.dart';
import 'package:bubbleplay_app/src/session/session_keys.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';
import '../support/phone_files.dart';
import 'stream_video_test.dart' show RecordingStream;

/// A session whose PC takes input.
Object? _live() => contractState('session', _connect);

void _connect(Map<String, Object?> state) => (state['session'] as Map)
  ..['link'] = 'Live'
  ..['secure'] = null
  ..['notice'] = null;

Finder _button(String name) => find.byKey(ValueKey('session-$name'));
Finder _key(String code) => find.byKey(ValueKey('key-$code'));

/// Mounts only the bar, with an echo line, as the session does.
Future<Echo> _mountBar(WidgetTester tester, FakeSessionKeys keys) async {
  tester.view.physicalSize = const Size(390, 780);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final echo = Echo();
  await tester.pumpWidget(
    MediaQuery(
      data: const MediaQueryData(size: Size(390, 780)),
      child: Directionality(
        textDirection: TextDirection.ltr,
        child: AppTheme(
          colors: AppColors.darkTheme,
          density: Density.touch,
          child: SizeClassScope(
            sizeClass: SizeClass.compact,
            child: EchoScope(
              echo: echo,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  EchoLine(echo),
                  const Spacer(),
                  KeyBar(keys: keys, live: true, panel: ValueNotifier(false), more: () => const <Widget>[]),
                ],
              ),
            ),
          ),
        ),
      ),
    ),
  );
  return echo;
}

void main() {
  testWidgets('six named buttons, the monitors one tap away, the rest in More', (tester) async {
    final app = await pumpApp(tester, phoneFilesState(), screen: Screen.phone, windows: false);
    expect(
      tester.widgetList<EdgeStripButton>(find.byType(EdgeStripButton)).map((button) => button.key),
      [
        for (final name in ['keyboard', 'monitors', 'touch-mode', 'keys', 'files', 'more']) ValueKey('session-$name'),
      ],
    );
    await tester.tap(_button('monitors'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Display 2'));
    await tester.pumpAndSettle();
    expect(app.actions, [
      {'SetMonitor': 1},
    ]);

    await tester.tap(_button('more'));
    await tester.pumpAndSettle();
    for (final name in ['mode', 'sound', 'fullscreen', 'settings']) {
      expect(_button(name), findsOneWidget, reason: name);
    }
    await tester.tap(_button('leave'));
    await tester.pumpAndSettle();
    expect(app.actions.last, 'Disconnect');
  });

  testWidgets('the modifiers sit above the open keyboard, and say what is held', (tester) async {
    final keys = FakeSessionKeys();
    await pumpApp(tester, _live(), screen: Screen.phone, windows: false, keys: keys);
    expect(find.byType(LatchKey), findsNothing);
    await tester.tap(_button('keyboard'));
    tester.view.viewInsets = const FakeViewPadding(bottom: 300);
    await tester.pumpAndSettle();
    expect(tester.getRect(find.byType(EdgeStrip)).bottom, Screen.phone.height - 300);

    await tester.tap(find.text('Ctrl'));
    await tester.longPress(find.text('Shift'));
    await tester.pumpAndSettle();
    expect(keys.state.value.modifiers, {Modifier.ctrl: KeyLatch.once, Modifier.shift: KeyLatch.locked});
    await tester.tap(find.text('Shift'));
    await tester.pump();
    await tester.tap(find.text('Ctrl'));
    await tester.pump();
    await tester.tap(find.text('Ctrl'));
    await tester.pumpAndSettle();
    expect(keys.state.value.modifiers, isEmpty);
    expect(keys.state.value.keyboard, isTrue, reason: 'letting go does not close the keyboard');
  });

  testWidgets('a held modifier shows once: under the bar, or in the open panel', (tester) async {
    final keys = FakeSessionKeys(
      const SessionKeysState(modifiers: {Modifier.ctrl: KeyLatch.locked}),
    );
    await pumpApp(tester, _live(), screen: Screen.phone, windows: false, keys: keys);
    expect(find.byType(LatchKey), findsNWidgets(Modifier.values.length));
    await tester.tap(_button('keys'));
    await tester.pumpAndSettle();
    expect(find.byType(LatchKey), findsNWidgets(Modifier.values.length));
  });

  testWidgets('a held key goes down once, repeats and comes up; hardware keys go on meanwhile',
      (tester) async {
    final keys = FakeSessionKeys();
    final stream = RecordingStream();
    await pumpApp(tester, _live(), screen: Screen.phone, windows: false, keys: keys, stream: stream);
    await tester.tap(_button('keys'));
    await tester.pumpAndSettle();
    final panel = tester.getRect(find.byType(EdgeStrip));
    await tester.tap(_button('fkeys'));
    await tester.pumpAndSettle();
    expect(tester.getRect(find.byType(EdgeStrip)), panel, reason: 'F1 to F12 take the same room');
    await tester.tap(_key('F5'));
    expect(keys.calls, ['F5 down', 'F5 up']);
    keys.calls.clear();
    await tester.tap(_button('fkeys'));
    await tester.pumpAndSettle();
    final finger = await tester.startGesture(tester.getCenter(_key('ArrowUp')));
    await tester.pump(const Duration(milliseconds: 350));
    await tester.pump(const Duration(milliseconds: 40));
    await finger.up();
    expect(keys.calls.first, 'ArrowUp down');
    expect(keys.calls.last, 'ArrowUp up');
    expect(keys.calls.sublist(1, keys.calls.length - 1), everyElement('ArrowUp repeat'));
    expect(keys.calls.length, greaterThan(3));
    await tester.sendKeyEvent(LogicalKeyboardKey.keyA);
    expect(stream.keys, isNotEmpty);
  });

  testWidgets('losing the PC lets go of a held key and closes the panel', (tester) async {
    final keys = FakeSessionKeys();
    final app = await pumpApp(tester, _live(), screen: Screen.phone, windows: false, keys: keys);
    await tester.tap(_button('keys'));
    await tester.pumpAndSettle();
    final finger = await tester.startGesture(tester.getCenter(_key('ArrowDown')));
    app.channel.push(contractState('session')); // reconnecting
    await tester.pumpAndSettle();
    expect(keys.calls, ['ArrowDown down', 'ArrowDown up']);
    expect(_button('paste'), findsNothing);
    await finger.up();
    await tester.tap(_button('keys'));
    await tester.pumpAndSettle();
    expect(_button('paste'), findsNothing);
  });

  testWidgets('the keyboard and the Keys panel take turns', (tester) async {
    final keys = FakeSessionKeys();
    await pumpApp(tester, _live(), screen: Screen.phone, windows: false, keys: keys);
    await tester.tap(_button('keyboard'));
    await tester.pumpAndSettle();
    await tester.tap(_button('keys'));
    await tester.pumpAndSettle();
    expect(keys.state.value.keyboard, isFalse);
    expect(_button('paste'), findsOneWidget);
    await tester.tap(_button('keyboard'));
    await tester.pumpAndSettle();
    expect(keys.state.value.keyboard, isTrue);
    expect(_button('paste'), findsNothing);
  });

  testWidgets('Copy and Alt Tab send their shortcut; their row becomes two where it is too narrow', (tester) async {
    final keys = FakeSessionKeys();
    await pumpApp(tester, _live(), screen: Screen.phone, windows: false, keys: keys);
    await tester.tap(_button('keys'));
    await tester.pumpAndSettle();
    for (final (name, call, said) in const [
      ('copy', 'shortcut 0', 'Ctrl+C sent'),
      ('alt-tab', 'shortcut 11', 'Alt+Tab sent'),
    ]) {
      keys.calls.clear();
      await tester.tap(_button(name));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      expect(keys.calls, [call]);
      expect(find.text(said), findsOneWidget);
    }
    expect(_button('paste'), findsOneWidget);
    await tester.pump(Motion.confirm);

    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    for (final (width, scale, rows) in const [(360.0, 1.0, 1), (320.0, 1.0, 2), (360.0, 2.0, 2)]) {
      tester.view.physicalSize = Size(width, 780);
      tester.platformDispatcher.textScaleFactorTestValue = scale;
      await tester.pumpAndSettle();
      final buttons = [
        for (final name in ['paste', 'copy', 'alt-tab', 'shortcuts']) tester.getRect(_button(name)),
      ];
      expect({for (final button in buttons) button.top}, hasLength(rows), reason: '$width px, text x$scale');
      expect(buttons.map((button) => button.height), everyElement(greaterThanOrEqualTo(44)));
      if (rows == 1) {
        for (final label in ['Paste', 'Copy', 'Alt Tab', 'Shortcuts']) {
          expect(tester.getSize(find.text(label)).height, lessThan(30), reason: '$label on one line');
        }
      }
    }
  });

  testWidgets('an empty clipboard says so', (tester) async {
    final keys = FakeSessionKeys()..paste = PasteResult.empty;
    await _mountBar(tester, keys);
    await tester.tap(_button('keys'));
    await tester.pumpAndSettle();
    await tester.tap(_button('paste'));
    await tester.pump();
    await tester.pump();
    expect(find.text('The phone clipboard is empty'), findsOneWidget);
    await tester.pump(Motion.confirm);
  });

  testWidgets('the platform\u2019s state arrives as the modifiers of the bar', (tester) async {
    final keys = MethodSessionKeys();
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      'bubbleplay/keys',
      const StandardMethodCodec().encodeMethodCall(
        const MethodCall('state', {
          'keyboard': true,
          'latched': ['ControlLeft'],
          'locked': ['MetaLeft'],
        }),
      ),
      (_) {},
    );
    expect(keys.state.value.keyboard, isTrue);
    expect(keys.state.value.held, 'Ctrl+Win');
    expect(keys.state.value.latch(Modifier.win), KeyLatch.locked);
  });
}
