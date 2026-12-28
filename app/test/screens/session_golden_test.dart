@Tags(['golden'])
library;

import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/session/session_files.dart';
import 'package:bubbleplay_app/src/session/session_pointer.dart';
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
    'placeholder': Scene(contractState('session_placeholder'), setUp: openStrip),
  });
}
