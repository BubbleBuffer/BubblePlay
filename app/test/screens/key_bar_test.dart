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
                  KeyBar(keys: keys, live: true, more: () => const <Widget>[]),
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
  testWidgets('the monitors and sending files are one tap away, the rest is in More', (tester) async {
    final files = FakeSessionFiles();
    final app = await pumpApp(tester, phoneFilesState(), screen: Screen.phone, windows: false, phoneFiles: files);
    await tester.tap(_button('attach'));
    await tester.pumpAndSettle();
    expect(files.calls, ['pick']);

    await tester.tap(_button('monitors'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Display 2'));
    await tester.pumpAndSettle();
    expect(app.actions, [
      {'SetMonitor': 1},
    ]);

    await tester.tap(_button('more'));
    await tester.pumpAndSettle();
    for (final name in ['files', 'mode', 'sound', 'fullscreen', 'settings']) {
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

  testWidgets('a held modifier shows once under the bar, with More last', (tester) async {
    final keys = FakeSessionKeys(
      const SessionKeysState(modifiers: {Modifier.ctrl: KeyLatch.locked}),
    );
    await pumpApp(tester, _live(), screen: Screen.phone, windows: false, keys: keys);
    expect(find.byType(LatchKey), findsNWidgets(Modifier.values.length));
    final buttons = find.descendant(of: find.byType(EdgeStrip), matching: find.byType(EdgeStripButton));
    expect(tester.widgetList<EdgeStripButton>(buttons).last.key, const ValueKey('session-more'));
  });

  testWidgets('a held key goes down once, repeats and comes up; hardware keys go on meanwhile',
      (tester) async {
    final keys = FakeSessionKeys();
    final stream = RecordingStream();
    await pumpApp(tester, _live(), screen: Screen.phone, windows: false, keys: keys, stream: stream);
    await tester.tap(_button('keys'));
    await tester.pumpAndSettle();
    await tester.tap(_key('F5'));
    expect(keys.calls, ['F5 down', 'F5 up']);
    keys.calls.clear();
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

  testWidgets('losing the PC lets go of a held key and closes the pad', (tester) async {
    final keys = FakeSessionKeys();
    final app = await pumpApp(tester, _live(), screen: Screen.phone, windows: false, keys: keys);
    await tester.tap(_button('arrows'));
    await tester.pumpAndSettle();
    final finger = await tester.startGesture(tester.getCenter(find.bySemanticsLabel('Down')));
    app.channel.push(contractState('session')); // reconnecting
    await tester.pumpAndSettle();
    expect(keys.calls, ['ArrowDown down', 'ArrowDown up']);
    expect(find.byType(ArrowPad), findsNothing);
    await finger.up();
    await tester.tap(_button('arrows'));
    await tester.pumpAndSettle();
    expect(find.byType(ArrowPad), findsNothing);
  });

  testWidgets('an empty clipboard says so', (tester) async {
    final keys = FakeSessionKeys()..paste = PasteResult.empty;
    await _mountBar(tester, keys);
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
