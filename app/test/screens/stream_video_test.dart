import 'dart:async';

import 'package:bubbleplay_app/src/session/key_bar.dart';
import 'package:bubbleplay_app/src/session/stream_channel.dart';
import 'package:bubbleplay_app/src/session/system_keys.dart' as keys;
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';

/// A stream channel that records what the screen sends and answers [texture].
class RecordingStream implements StreamChannel {
  int? texture;
  final rects = <List<double>>[];
  final chrome = <List<Rect>>[];
  final fullscreen = <bool>[];
  final pointers = <StreamPointer>[];
  final keys = <List<Object>>[];
  final follows = <bool>[];
  final cursors = StreamController<Offset>.broadcast();

  @override
  Stream<Offset> get cursor => cursors.stream;

  @override
  Future<void> followCursor(bool on) async => follows.add(on);

  @override
  Future<int?> textureId() async => texture;

  @override
  Future<void> setVideoRect(double x, double y, double width, double height, double ratio) async =>
      rects.add([x, y, width, height, ratio]);

  @override
  Future<void> setChromeRects(List<Rect> rects) async => chrome.add(rects);

  @override
  Future<void> setFullscreen(bool on) async => fullscreen.add(on);

  @override
  Future<void> pointer(StreamPointer event) async => pointers.add(event);

  @override
  Future<void> key({required int usage, required bool down, required int modifiers}) async =>
      keys.add([usage, down]);
}

Object? sessionWith(String resolution) => contractState('session', (state) {
      final session = (state['session'] as Map).cast<String, Object?>();
      final stats = (session['stats'] as Map).cast<String, Object?>();
      stats['resolution'] = resolution;
      session['crop'] = null;
    });

void main() {
  testWidgets('waits for the picture, then shows the texture', (tester) async {
    final stream = RecordingStream();
    final live = contractState('session', (state) {
      final session = (state['session'] as Map).cast<String, Object?>();
      final stats = (session['stats'] as Map).cast<String, Object?>();
      stats['resolution'] = '1920x1080';
      session
        ..['crop'] = null
        ..['link'] = 'Live';
    });
    await pumpApp(tester, live, stream: stream);
    expect(find.text('Starting video\u2026'), findsOneWidget);
    expect(find.byType(Texture), findsNothing);

    stream.texture = 7;
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump();
    expect(find.text('Starting video\u2026'), findsNothing);
    final texture = tester.widget<Texture>(find.byType(Texture));
    expect(texture.textureId, 7);
  });

  testWidgets('reports where the picture sits, in physical pixels, at the stream aspect',
      (tester) async {
    final stream = RecordingStream()..texture = 3;
    await pumpApp(tester, sessionWith('1600x900'), stream: stream);
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump();
    await tester.pump();
    expect(stream.rects, isNotEmpty);
    final rect = stream.rects.last;
    // The window is 1000x720 at ratio 1: a 16:9 picture fills the width, centred vertically.
    expect(rect[2], closeTo(1000, 0.5));
    expect(rect[3], closeTo(562.5, 0.5));
    expect(rect[1], closeTo((720 - 562.5) / 2, 0.5));
    expect(rect[4], 1);
  });

  testWidgets('Windows sends no pointer or key events from Dart', (tester) async {
    final stream = RecordingStream()..texture = 3;
    await pumpApp(tester, sessionWith('1600x900'), stream: stream);
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump();
    final gesture = await tester.startGesture(const Offset(500, 360));
    await gesture.up();
    await tester.sendKeyEvent(LogicalKeyboardKey.keyA);
    expect(stream.pointers, isEmpty);
    expect(stream.keys, isEmpty);
  });

  testWidgets('Android forwards touch relative to the whole video area', (tester) async {
    final stream = RecordingStream()..texture = 3;
    await pumpApp(
      tester,
      sessionWith('1600x900'),
      stream: stream,
      screen: Screen.phone,
      windows: false,
    );
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump();
    // All of it, beside the picture too: a trackpad needs the room. The platform knows the picture.
    final gesture = await tester.startGesture(const Offset(100, 550));
    await gesture.moveTo(const Offset(120, 560));
    await gesture.up();
    expect(stream.pointers.map((p) => p.kind), ['down', 'move', 'up']);
    final down = stream.pointers.first;
    expect(down.x, closeTo(100, 0.5));
    expect(down.y, closeTo(550, 0.5));
    expect(down.areaWidth, closeTo(390, 0.5));
    expect(down.areaHeight, closeTo(tester.getRect(find.byType(KeyBar)).top, 0.5));
  });

  testWidgets('Android forwards physical keys, Escape too', (tester) async {
    final stream = RecordingStream()..texture = 3;
    await pumpApp(tester, sessionWith('1600x900'), stream: stream, windows: false);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.keyA);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.keyA);
    expect(stream.keys, [
      [PhysicalKeyboardKey.keyA.usbHidUsage, true],
      [PhysicalKeyboardKey.keyA.usbHidUsage, false],
    ]);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    expect(stream.keys.length, 4);
  });

  testWidgets('Ctrl and the wheel zoom the picture the pointer is over without the keyboard focus, the wheel alone does not',
      (tester) async {
    final stream = RecordingStream()..texture = 3;
    await pumpApp(
      tester,
      contractState('session', (state) {
        final session = (state['session'] as Map).cast<String, Object?>();
        session['captured'] = false;
        session['crop'] = null;
      }),
      stream: stream,
    );
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump();
    final before = stream.rects.last[2];
    final saved = keys.controlDown;
    addTearDown(() => keys.controlDown = saved);

    final wheel = TestPointer(1, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(wheel.hover(const Offset(500, 360)));
    keys.controlDown = () => false;
    for (var i = 0; i < 10; i++) {
      await tester.sendEventToBinding(wheel.scroll(const Offset(0, -100)));
    }
    await tester.pump();
    expect(stream.rects.last[2], closeTo(before, 1), reason: 'no Ctrl, nothing zooms');

    keys.controlDown = () => true;
    for (var i = 0; i < 10; i++) {
      await tester.sendEventToBinding(wheel.scroll(const Offset(0, -100)));
    }
    await tester.pump();
    await tester.pump();
    expect(stream.rects.last[2], closeTo(before * 2, 1), reason: 'Ctrl in the system zooms');
  });

  testWidgets('a crop sits in the desktop; zoomed, the pointer still maps over the whole desktop',
      (tester) async {
    final stream = RecordingStream()..texture = 3;
    final app = await pumpApp(
      tester,
      contractState('session', (state) {
        final session = (state['session'] as Map).cast<String, Object?>();
        (session['stats'] as Map)['resolution'] = '800x450';
        session['crop'] = {'desktop_h': 900, 'desktop_w': 1600, 'h': 0.8, 'w': 0.6, 'x': 0.2, 'y': 0.1};
      }),
      stream: stream,
    );
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump();
    // The desktop is 1000x562.5 in the 1000x720 window; the crop is its middle 60% by 80%.
    final shown = tester.getRect(find.byType(Texture));
    expect(shown.left, closeTo(200, 0.5));
    expect(shown.top, closeTo(78.75 + 56.25, 0.5));
    expect(shown.size, within(distance: 0.5, from: const Size(600, 450)));

    final wheel = TestPointer(1, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(wheel.hover(const Offset(500, 360)));
    for (var i = 0; i < 10; i++) {
      await tester.sendEventToBinding(wheel.scroll(const Offset(0, -100)));
    }
    await tester.pump();
    await tester.pump();
    // The platform maps the pointer through the whole desktop's rectangle, not the crop's.
    final rect = stream.rects.last;
    expect(rect[0], closeTo(-500, 1));
    expect(rect[1], closeTo(-202.5, 1));
    expect(rect[2], closeTo(2000, 1));
    expect(rect[3], closeTo(1125, 1));
    // And the PC is told what is in view, as fractions of the desktop.
    final view = (app.actions.last as Map)['SetZoomView'] as Map;
    expect(view['zoom'], closeTo(2, 1e-6));
    expect([view['x'], view['y'], view['w'], view['h']],
        [closeTo(0.25, 1e-3), closeTo(0.18, 1e-3), closeTo(0.5, 1e-3), closeTo(0.64, 1e-3)]);
  });

  testWidgets('zoomed in Work mode the view follows the newest cursor sample; unzoomed it asks for none',
      (tester) async {
    final stream = RecordingStream()..texture = 3;
    await pumpApp(
      tester,
      contractState('session', (state) {
        final session = (state['session'] as Map).cast<String, Object?>();
        (session['stats'] as Map)['resolution'] = '1600x900';
        session['crop'] = null;
        session['mode'] = 'Work';
      }),
      stream: stream,
    );
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump();
    expect(stream.follows, isEmpty, reason: 'unzoomed: the platform is not asked for the cursor');
    stream.cursors.add(const Offset(0.9, 0.5));
    await tester.idle();
    await tester.pump();
    expect(stream.rects.last[0], closeTo(0, 0.5), reason: 'unzoomed: the picture does not move');

    final wheel = TestPointer(1, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(wheel.hover(const Offset(500, 360)));
    for (var i = 0; i < 10; i++) {
      await tester.sendEventToBinding(wheel.scroll(const Offset(0, -100)));
    }
    await tester.pump();
    await tester.pump();
    expect(stream.follows, [true]);

    // A burst between two frames moves the view once, to the newest position.
    for (final x in [0.1, 0.3, 0.5, 0.7, 0.9]) {
      stream.cursors.add(Offset(x, 0.5));
    }
    await tester.idle();
    await tester.pump();
    await tester.pump();
    expect(stream.rects.last[0], closeTo(-1000, 1));
    expect(stream.rects.last[1], closeTo(-202.5, 1));

    for (var i = 0; i < 10; i++) {
      await tester.sendEventToBinding(wheel.scroll(const Offset(0, 100)));
    }
    await tester.pump();
    expect(stream.follows, [true, false]);
  });
}
