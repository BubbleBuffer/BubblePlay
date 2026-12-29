import 'dart:convert';
import 'dart:io';

import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/session/cursor_shape.dart';
import 'package:bubbleplay_app/src/session/echo.dart';
import 'package:bubbleplay_app/src/session/key_bar.dart';
import 'package:bubbleplay_app/src/session/pointer_surface.dart';
import 'package:bubbleplay_app/src/session/session_pointer.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';
import 'stream_video_test.dart' show RecordingStream, sessionWith;

/// Mounts only the bar, with an echo line and a pointer, as the session does.
Future<Echo> _mountBar(WidgetTester tester, FakeSessionPointer pointer) async {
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
                  KeyBar(
                    keys: FakeSessionKeys(),
                    pointer: pointer,
                    live: true,
                    panel: ValueNotifier(false),
                    more: () => const <Widget>[],
                  ),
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
  Future<RecordingStream> open(WidgetTester tester, SessionPointer pointer) async {
    final stream = RecordingStream()..texture = 3;
    await pumpApp(
      tester,
      sessionWith('1600x900'),
      stream: stream,
      pointer: pointer,
      screen: Screen.phone,
      windows: false,
    );
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump();
    return stream;
  }

  testWidgets('the key bar and the settings switch the same touch mode', (tester) async {
    final pointer = FakeSessionPointer();
    await open(tester, pointer);
    await tester.tap(find.byKey(const ValueKey('session-touch-mode')));
    await tester.pump();
    expect(pointer.settings.value.mode, TouchMode.direct);
    expect(find.bySemanticsLabel('Touch mode, Direct touch'), findsOneWidget);

    await tapControl(tester, 'settings');
    await tester.tap(find.text('Trackpad'));
    await tester.tap(find.byKey(const ValueKey('session-tap-to-click')));
    final speed = tester.getRect(find.byType(BbSlider));
    await tester.tapAt(speed.centerRight - const Offset(2, 0));
    await tester.pumpAndSettle();
    expect(pointer.settings.value.mode, TouchMode.trackpad);
    expect(pointer.settings.value.tapToClick, isFalse);
    expect(pointer.settings.value.speed, 9);
    expect(find.text('9 / 9'), findsOneWidget);
  });

  testWidgets('switching the touch mode says which mode is on', (tester) async {
    final pointer = FakeSessionPointer();
    await _mountBar(tester, pointer);
    await tester.tap(find.byKey(const ValueKey('session-touch-mode')));
    await tester.pump();
    await tester.pump();
    expect(find.text('Direct touch: tap where you want to click'), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('session-touch-mode')));
    await tester.pump();
    await tester.pump();
    expect(find.text('Trackpad: drag anywhere to move the pointer'), findsOneWidget);
    await tester.pump(Motion.confirm);
  });

  testWidgets('the picture and the cursor sit where the platform says; the chip resets the zoom',
      (tester) async {
    final pointer = FakeSessionPointer();
    final stream = await open(tester, pointer);
    final area = Size(390, tester.getRect(find.byType(KeyBar)).top);
    expect(pointer.calls, [area], reason: 'known before the first touch');
    expect(find.byType(ZoomControl), findsNothing);

    final top = (area.height - 390 * 9 / 16) / 2;
    pointer.view.value = PointerView(zoom: 2, offset: Offset(-100, -top), shown: true, cursor: const Offset(.5, 0));
    await tester.pump();
    final picture = tester.getRect(find.byType(Texture));
    expect(picture.topLeft, within(distance: .5, from: Offset(-100, top)));
    expect(picture.width, closeTo(780, .5));
    // The cursor's tip: the middle of the picture's top edge.
    expect(
      find.descendant(of: find.byType(PointerSurface), matching: find.byType(CustomPaint)).first,
      paints
        ..something(
          (method, arguments) =>
              method == #translate &&
              (Offset(arguments[0] as double, arguments[1] as double) - Offset(290, top)).distance < .5,
        ),
    );

    stream.pointers.clear();
    await tester.tap(find.text('200%'));
    expect(pointer.calls.last, 'reset');
    expect(stream.pointers, isEmpty, reason: 'a tap on the chip is not one on the PC');
  });

  testWidgets('the platform\u2019s state arrives', (tester) async {
    final pointer = MethodSessionPointer();
    Future<void> send(String method, Map<String, Object> state) =>
        tester.binding.defaultBinaryMessenger.handlePlatformMessage(
          'bubbleplay/pointer',
          const StandardMethodCodec().encodeMethodCall(MethodCall(method, state)),
          (_) {},
        );
    await send('settings', {'direct': true, 'speed': 7, 'tapToClick': false});
    final settings = pointer.settings.value;
    expect((settings.mode, settings.speed, settings.tapToClick), (TouchMode.direct, 7, false));
    await send('view', {
      'zoom': 2.0, 'x': -10.0, 'y': -20.0, 'cursorX': .25, 'cursorY': .75, 'shown': true, 'kind': 5, //
    });
    final view = pointer.view.value;
    expect((view.zoom, view.offset, view.cursor), (2.0, const Offset(-10, -20), const Offset(.25, .75)));
    expect((view.shown, view.shape), (true, CursorShape.resizeNS));
  });

  test('the cursor shapes are those of the protocol, in its order', () {
    final fixture = jsonDecode(File('../fixtures/cursor-types.json').readAsStringSync()) as Map;
    expect(
      [for (final shape in CursorShape.values) shape.name.toLowerCase()],
      [for (final type in fixture['types'] as List) ((type as Map)['name'] as String).toLowerCase()],
    );
  });
}
