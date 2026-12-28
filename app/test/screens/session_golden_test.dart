@Tags(['golden'])
library;

import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/session/session_files.dart';
import 'package:bubbleplay_app/src/session/session_pointer.dart';
import 'package:bubbleplay_app/src/session/stream_covers.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';
import '../support/phone_files.dart';
import 'stream_video_test.dart' show RecordingStream;

/// Taps the tab so the strip is open in the picture.
Future<void> openStrip(WidgetTester tester) async {
  await tester.tap(find.byType(EdgeTab));
  await tester.pumpAndSettle();
}

/// Opens Settings from the open strip.
Future<void> openSettings(WidgetTester tester) async {
  await openStrip(tester);
  final settings = find.descendant(of: find.byType(EdgeStrip), matching: find.text('Settings'));
  // The strip scrolls when its controls do not fit the width, so bring Settings into view first.
  await tester.ensureVisible(settings);
  await tester.pumpAndSettle();
  await tester.tap(settings);
  await tester.pumpAndSettle();
}

/// Opens the Shortcuts menu from the strip.
Future<void> openShortcutsMenu(WidgetTester tester) async {
  await openStrip(tester);
  final shortcuts = find.descendant(of: find.byType(EdgeStrip), matching: find.text('Shortcuts'));
  await tester.ensureVisible(shortcuts);
  await tester.pumpAndSettle();
  await tester.tap(shortcuts);
  await tester.pumpAndSettle();
}

/// Shows the stream metrics through Settings, Diagnostics.
Future<void> openStats(WidgetTester tester) async {
  await openSettings(tester);
  await tester.ensureVisible(find.text('Show'));
  await tester.pumpAndSettle();
  await tester.tap(find.text('Show'));
  await tester.pumpAndSettle();
  Navigator.of(tester.element(find.text('Stream metrics'))).pop();
  await tester.pumpAndSettle();
}

/// Opens the keyboard and holds Ctrl for the next key.
Future<void> openKeyboard(WidgetTester tester) async {
  await tester.tap(find.byKey(const ValueKey('session-keyboard')));
  await tester.pumpAndSettle();
  await tester.tap(find.text('Ctrl'));
  await tester.pumpAndSettle();
}

/// The pad of keys, with Shift locked.
Future<void> openKeysPad(WidgetTester tester) async {
  await tester.tap(find.byKey(const ValueKey('session-keys')));
  await tester.pumpAndSettle();
  await tester.longPress(find.text('Shift'));
  await tester.pumpAndSettle();
}

/// The session with a PC that takes input.
void _connected(Map<String, Object?> state) => (state['session'] as Map)
  ..['link'] = 'Live'
  ..['secure'] = null
  ..['notice'] = null;

/// Waits for the picture.
Future<void> _picture(WidgetTester tester) async {
  await tester.pump(const Duration(milliseconds: 600));
  await tester.pump();
}

/// A session on a phone with a picture and the platform's [view] of it.
Scene _pointing(PointerView view) => Scene(
      contractState('session', (state) {
        _connected(state);
        final session = state['session'] as Map;
        session
          ..['captured'] = false
          ..['crop'] = null;
        (session['files'] as Map)['drop_progress'] = null;
      }),
      setUp: _picture,
      stream: RecordingStream()..texture = 1,
      pointer: FakeSessionPointer(view),
      sizes: const [Screen.phone],
    );

/// A connected session on a phone, with the picture behind it.
Scene _phone({void Function(Map<Object?, Object?> session)? edit, Future<void> Function(WidgetTester tester)? then}) => Scene(
      contractState('session', (state) {
        _connected(state);
        final session = state['session'] as Map;
        session
          ..['captured'] = false
          ..['crop'] = null;
        (session['files'] as Map)['drop_progress'] = null;
        edit?.call(session);
      }),
      setUp: (tester) async {
        await _picture(tester);
        await then?.call(tester);
      },
      stream: RecordingStream()..texture = 1,
      sizes: const [Screen.phone],
    );

/// Files on a phone, with the picture behind them.
Scene _files({bool offer = false, Future<void> Function(WidgetTester tester)? then, FakeSessionFiles? files}) => Scene(
      phoneFilesState(offer: offer),
      setUp: (tester) async {
        await _picture(tester);
        await then?.call(tester);
      },
      stream: RecordingStream()..texture = 1,
      phoneFiles: files,
      sizes: const [Screen.phone],
    );

/// A finished download says so and can be opened.
Scene _saved() {
  final files = FakeSessionFiles();
  return _files(
    files: files,
    then: (tester) async {
      files.say(const FileNotice(FileNoticeKind.downloaded, name: 'plan.pdf', id: 3));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
    },
  );
}

/// The picker of the PC's monitors.
Future<void> openMonitors(WidgetTester tester) async {
  await openStrip(tester);
  await tester.tap(find.byKey(const ValueKey('session-monitors')));
  await tester.pumpAndSettle();
}

/// Back from the background: the last frame until the picture is live.
Scene _frozen() {
  final covers = FakeStreamCovers();
  return Scene(
    contractState('session', (state) {
      _connected(state);
      final session = state['session'] as Map;
      session
        ..['link'] = {'Reconnecting': {'attempt': 1, 'secs': 1}}
        ..['captured'] = false
        ..['crop'] = null;
      (session['files'] as Map)['drop_progress'] = null;
    }),
    setUp: (tester) async {
      await _picture(tester);
      final image = MemoryImage(await _desktop(tester));
      await tester.runAsync(() => precacheImage(image, tester.element(find.byType(EdgeTab))));
      covers.frozen.value = FrozenPicture(image);
      await tester.pump();
      await tester.pump();
    },
    stream: RecordingStream()..texture = 1,
    covers: covers,
    sizes: const [Screen.phone],
  );
}

/// A drawn desktop with one window.
Future<Uint8List> _desktop(WidgetTester tester) async {
  final recorder = ui.PictureRecorder();
  Canvas(recorder)
    ..drawColor(const Color(0xFF2F6F9F), BlendMode.src)
    ..drawRect(const Rect.fromLTWH(24, 16, 80, 46), Paint()..color = const Color(0xFFF2F2F2))
    ..drawRect(const Rect.fromLTWH(24, 16, 80, 6), Paint()..color = const Color(0xFFB0B8C0))
    ..drawRect(const Rect.fromLTWH(0, 84, 160, 6), Paint()..color = const Color(0xFF202830));
  final bytes = await tester.runAsync(() async {
    final image = await recorder.endRecording().toImage(160, 90);
    return (await image.toByteData(format: ui.ImageByteFormat.png))!.buffer.asUint8List();
  });
  return bytes!;
}

void main() {
  goldenScenes('session', {
    'closed': contractState('session'),
    'strip': Scene(contractState('session'), setUp: openStrip),
    'stats': Scene(contractState('session'), setUp: openStats),
    'settings': Scene(contractState('session'), setUp: openSettings),
    'typing': Scene(contractState('session', _connected), setUp: openKeyboard, sizes: const [Screen.phone]),
    'keys': Scene(contractState('session', _connected), setUp: openKeysPad, sizes: const [Screen.phone]),
    'trackpad': _pointing(const PointerView(shown: true, cursor: Offset(.6, .4))),
    'zoomed': _pointing(const PointerView(shown: true, zoom: 2.5, offset: Offset(-292.5, -535))),
    'offer': _files(offer: true),
    'files': _files(then: openFilesPanel),
    'saved': _saved(),
    'shortcuts': _phone(then: openShortcutsMenu),
    'captured': _phone(
      edit: (session) => session
        ..['mode'] = 'Game'
        ..['captured'] = true,
    ),
    'deny': _phone(
      edit: (session) => session['secure'] = {
        'kind': 'Uac', 'view': true, 'deny': true, 'input': false, 'deny_pending': false, 'deny_error': null,
      },
    ),
    'phonesettings': _files(then: openPhoneSettings),
    'phonedisplay': _files(
      then: (tester) async {
        await openPhoneSettings(tester);
        await tester.drag(find.text('Keep screen on'), const Offset(0, -900), warnIfMissed: false);
        await tester.pumpAndSettle();
      },
    ),
    'monitors': _phone(
      edit: (session) => session
        ..['follow_window_available'] = true
        ..['follow_window'] = true,
      then: openMonitors,
    ),
    'frozen': _frozen(),
    'placeholder': Scene(contractState('session_placeholder'), setUp: openStrip),
  });
}
