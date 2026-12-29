
import 'package:bb_files/bb_files.dart' show PickedFile;
import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/model/model.dart' show describeFileError, formatBytes;
import 'package:bubbleplay_app/src/session/game_hint.dart' show gameHintTime;
import 'package:bubbleplay_app/src/session/stream_channel.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';
import 'stream_video_test.dart' show RecordingStream;

/// A finder for text inside the open strip (the tab shows some of the same words).
Finder inStrip(String text) =>
    find.descendant(of: find.byType(EdgeStrip), matching: find.text(text));

/// Pumps the session and opens the strip by tapping the tab.
Future<TestApp> openStrip(
  WidgetTester tester,
  Object? state, {
  Screen screen = Screen.desktop,
  bool windows = true,
  StreamChannel? stream,
}) async {
  final app = await pumpApp(tester, state, screen: screen, windows: windows, stream: stream);
  await tester.tap(find.byType(EdgeTab));
  await tester.pumpAndSettle();
  return app;
}

final Finder blackArea = find.byWidgetPredicate(
  (widget) => widget is ColoredBox && widget.color == const Color(0xFF000000),
);

/// Clears the fixture's secure card, notice and reconnect, leaving a live session.
void _noSecureNotice(Map<String, Object?> state) {
  final session = state['session'] as Map;
  session
    ..['secure'] = null
    ..['notice'] = null
    ..['link'] = 'Live';
  (session['files'] as Map)['drop_progress'] = null;
}

/// A live session in Work mode with no notice, drop or offer; [edit] changes the session.
Object? _plainSession([void Function(Map<String, Object?> session)? edit]) =>
    contractState('session', (snapshot) {
      final session = snapshot['session']! as Map<String, Object?>;
      final files = session['files']! as Map<String, Object?>;
      session
        ..['link'] = 'Live'
        ..['secure'] = null
        ..['notice'] = null
        ..['mode'] = 'Work'
        ..['captured'] = false
        ..['released'] = false
        ..['clipboard_pending'] = false;
      files
        ..['drag'] = null
        ..['drop_progress'] = null
        ..['offer'] = null;
      edit?.call(session);
    });

void main() {
  testWidgets('Back closes the menu of the key bar and the Keys panel, then asks before it leaves', (tester) async {
    final app = await pumpApp(tester, contractState('session', _noSecureNotice), screen: Screen.phone, windows: false);
    await openControls(tester);
    expect(find.text('Leave'), findsOneWidget);
    Future<void> back() async {
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
    }

    await back();
    expect(find.text('Leave'), findsNothing);
    await tapControl(tester, 'keys');
    await back();
    expect(find.byKey(const ValueKey('session-paste')), findsNothing);
    expect(find.text('Cancel'), findsNothing, reason: 'the panel closes first');
    await back();
    await tester.tap(find.text('Cancel').last);
    await tester.pumpAndSettle();
    expect(app.actions, isNot(contains('Disconnect')));
    await back();
    await tester.tap(find.text('Leave'));
    await tester.pumpAndSettle();
    expect(app.actions.last, 'Disconnect');
  });

  testWidgets('a monitor the PC refuses is said once', (tester) async {
    final app = await pumpApp(tester, contractState('session', _noSecureNotice));
    final refused = contractState('session', (state) {
      _noSecureNotice(state);
      (state['session'] as Map)['monitor_error'] = 'That monitor is off.';
    });
    app.channel.push(refused);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    app.channel.push(refused);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.text('That monitor is off.'), findsOneWidget);
    await tester.pumpAndSettle(const Duration(seconds: 1));
  });

  group('the placeholder session', () {
    testWidgets('fills the screen with black under the session chrome', (tester) async {
      await pumpApp(tester, contractState('session'));
      expect(blackArea, findsOneWidget);
      expect(find.byType(EdgeTab), findsOneWidget);
      expect(find.byType(EdgeStrip), findsNothing);
    });

    testWidgets('shows the same on a phone', (tester) async {
      await pumpApp(tester, contractState('session'), screen: Screen.phone, windows: false);
      expect(blackArea, findsOneWidget);
      expect(find.byType(NoticeBanner), findsOneWidget);
      expect(find.byType(EdgeTab), findsNothing, reason: 'the controls are in the key bar');
    });

    testWidgets('the tab names the PC and the state of the connection', (tester) async {
      await pumpApp(tester, contractState('session'));
      expect(find.text('Studio'), findsOneWidget);
      expect(find.text('Reconnecting\u2026'), findsOneWidget);
    });

    testWidgets('tapping the tab opens the strip', (tester) async {
      await openStrip(tester, contractState('session'));
      expect(find.byType(EdgeStrip), findsOneWidget);
      expect(inStrip('Monitors'), findsOneWidget);
      expect(inStrip('Game'), findsOneWidget);
      expect(inStrip('Mute'), findsOneWidget);
      expect(inStrip('Settings'), findsOneWidget);
      expect(inStrip('Leave'), findsOneWidget);
    });
  });

  group('game mode', () {
    testWidgets('tells where the pointer went and how to get it back, then goes away', (tester) async {
      await pumpApp(tester, contractState('session', _noSecureNotice));
      expect(find.textContaining('Ctrl+Alt+Shift+Z releases it'), findsOneWidget);
      await tester.pump(gameHintTime + const Duration(seconds: 1));
      expect(find.textContaining('Ctrl+Alt+Shift+Z'), findsNothing);

    });

    testWidgets('tells how to capture the pointer again once it is released', (tester) async {
      await pumpApp(
        tester,
        contractState('session', (state) {
          _noSecureNotice(state);
          (state['session'] as Map)['captured'] = false;
          (state['session'] as Map)['released'] = true;
        }),
      );
      expect(find.textContaining('Ctrl+Alt+Shift+Z captures it again'), findsOneWidget);
      await tester.pump(gameHintTime + const Duration(seconds: 1));
    });

    testWidgets('promises nothing when the pointer is free only because the window lost focus', (tester) async {
      await pumpApp(
        tester,
        contractState('session', (state) {
          _noSecureNotice(state);
          (state['session'] as Map)['captured'] = false;
        }),
      );
      expect(find.textContaining('Ctrl+Alt+Shift+Z'), findsNothing);
    });

    testWidgets('says nothing in Work mode', (tester) async {
      await pumpApp(
        tester,
        contractState('session', (state) {
          _noSecureNotice(state);
          (state['session'] as Map)['mode'] = 'Work';
        }),
      );
      expect(find.textContaining('Ctrl+Alt+Shift'), findsNothing);
    });
  });

  group('session actions', () {
    testWidgets('the pointer button names the mode and switches to the other', (tester) async {
      final app = await openStrip(tester, contractState('session'));
      await tester.tap(inStrip('Game'));
      await tester.pump();
      expect(app.actions.single, {'SetMode': 'Work'});
    });

    testWidgets('in Work the pointer button switches to Game', (tester) async {
      final app = await openStrip(tester, contractState('session_placeholder'));
      await tester.tap(inStrip('Work'));
      await tester.pump();
      expect(app.actions.single, {'SetMode': 'Game'});
    });

    testWidgets('Leave sends Disconnect', (tester) async {
      final app = await openStrip(tester, contractState('session'));
      await tester.tap(inStrip('Leave'));
      await tester.pump();
      expect(app.actions.single, 'Disconnect');
    });

    testWidgets('Fullscreen fills the screen and Exit fullscreen gives it back', (tester) async {
      final stream = RecordingStream();
      await openStrip(tester, contractState('session'), stream: stream);
      await tester.tap(inStrip('Fullscreen'));
      await tester.pumpAndSettle();
      await tester.tap(inStrip('Exit fullscreen'));
      await tester.pumpAndSettle();
      expect(stream.fullscreen, [true, false]);
    });

    testWidgets('a phone starts in full screen as the setting says and follows a change of it', (tester) async {
      final stream = RecordingStream();
      final settings = FakePhoneSettings();
      await pumpApp(
        tester,
        contractState('session'),
        screen: Screen.phone,
        windows: false,
        stream: stream,
        phoneSettings: settings,
      );
      expect(stream.fullscreen, [true]);
      await settings.setStartFullscreen(false);
      await tester.pump();
      expect(stream.fullscreen, [true, false]);
      await tapControl(tester, 'fullscreen');
      await tester.pumpWidget(const SizedBox());
      expect(stream.fullscreen, [true, false, true, false], reason: 'leaving gives the screen back');
    });

    testWidgets('Escape opens and closes the strip', (tester) async {
      final app = await pumpApp(tester, contractState('session'));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.byType(EdgeStrip), findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.byType(EdgeStrip), findsNothing);
      expect(app.actions, isEmpty);
    });
  });

  group('the remote clipboard', () {
    testWidgets('the button is not there until the PC has sent a clipboard', (tester) async {
      await openStrip(tester, contractState('session_placeholder'));
      expect(inStrip('Copy'), findsNothing);
    });

    testWidgets('a pending clipboard shows the button and tapping it asks for the copy', (tester) async {
      final state = contractState('session', (snapshot) {
        (snapshot['session']! as Map<String, Object?>)['clipboard_pending'] = true;
      });
      final app = await openStrip(tester, state);
      await tester.tap(inStrip('Copy'));
      await tester.pump();
      expect(app.actions.single, 'CopyRemoteClipboard');
    });

    testWidgets('a manual copy echoes once the pending clip clears, on phone and Windows', (tester) async {
      for (final (screen, windows, said) in [
        (Screen.phone, false, 'Copied to this phone'),
        (Screen.desktop, true, 'Copied to this PC'),
      ]) {
        final app = await pumpApp(
          tester,
          _plainSession((session) {
            session['clipboard_pending'] = true;
          }),
          screen: screen,
          windows: windows,
        );
        await tapControl(tester, 'copy-clipboard');
        expect(app.actions.single, 'CopyRemoteClipboard', reason: '$screen');
        expect(find.text(said), findsNothing, reason: '$screen waits for the clip to clear');
        app.channel.push(_plainSession());
        await tester.pumpAndSettle();
        expect(find.text(said), findsOneWidget, reason: '$screen');
      }
    });

    testWidgets('Settings has Copy from the PC automatically and flipping it sends SetAutoCopy', (tester) async {
      final app = await openStrip(tester, contractState('session'));
      await tester.tap(inStrip('Settings'));
      await tester.pumpAndSettle();
      await tester.tap(find.byType(Toggle).at(1));
      await tester.pump();
      expect(app.actions.single, {'SetAutoCopy': false});
    });
  });

  group('files', () {
    Object? filesState({bool available = true, String? status}) => contractState('session', (snapshot) {
          final files = (snapshot['session']! as Map<String, Object?>)['files']! as Map<String, Object?>;
          files['capable'] = true;
          files['available'] = available;
          files['status'] = status;
          if (!available) {
            files['offer'] = null;
            files['rows'] = <Object?>[];
          }
        });

    testWidgets('the button is only there when the PC can take files', (tester) async {
      await openStrip(
        tester,
        contractState('session', (snapshot) {
          final files = (snapshot['session']! as Map<String, Object?>)['files']! as Map<String, Object?>;
          files['capable'] = false;
        }),
      );
      expect(inStrip('Files'), findsNothing);
    });

    testWidgets('the panel shows the offer and the transfers and sends what is pressed', (tester) async {
      final app = await openStrip(tester, filesState());
      app.files.picked = [PickedFile.bytes('a.txt', Uint8List(0), path: 'C:\\Users\\me\\a.txt')];
      await tester.tap(inStrip('Files'));
      await tester.pumpAndSettle();
      expect(find.text('2 files from PC · 3.0 MB'), findsOneWidget);
      expect(find.text('1.0 MB of 2.0 MB · sending to PC'), findsOneWidget);
      expect(find.text('The file arrived damaged; nothing was kept.'), findsOneWidget);
      await tester.tap(find.text('Download'));
      await tester.tap(find.text('Cancel'));
      await tester.tap(find.text('Dismiss'));
      await tester.tap(
        find.byWidgetPredicate((w) => w is Button && w.semanticLabel == 'Hide the files offered by the PC'),
      );
      await tester.tap(find.text('Send files'));
      await tester.pump();
      expect(app.actions, [
        {'Files': 'Download'},
        {'Files': {'Cancel': {'id': 1}}},
        {'Files': {'Dismiss': {'id': 2}}},
        {'Files': 'DismissOffer'},
        {'Files': {'Send': {'paths': ['C:\\Users\\me\\a.txt']}}},
      ]);
    });

    testWidgets('while files are not available the panel says why and offers nothing', (tester) async {
      await openStrip(tester, filesState(available: false, status: 'Files are paused on the Windows secure desktop.'));
      await tester.tap(inStrip('Files'));
      await tester.pumpAndSettle();
      expect(find.text('Files are paused on the Windows secure desktop.'), findsOneWidget);
      expect(find.text('Send files'), findsNothing);
    });

    testWidgets('dropped and pasted files read as the web viewer words them', (tester) async {
      await openStrip(
        tester,
        contractState('session', (snapshot) {
          final files = (snapshot['session']! as Map<String, Object?>)['files']! as Map<String, Object?>;
          files['capable'] = true;
          files['available'] = true;
          files['rows'] = [
            for (final (id, purpose, state) in [
              (1, 'Drop', 'Done'),
              (2, 'Paste', 'Done'),
              (3, 'Drop', 'Cancelled'),
              (4, 'Drop', 'Verifying'),
            ])
              {'id': id, 'direction': 'Up', 'name': 'f$id', 'size': 10, 'bytes': 10, 'state': state, 'error': null, 'purpose': purpose},
          ];
        }),
      );
      await tester.tap(inStrip('Files'));
      await tester.pumpAndSettle();
      for (final text in ['Dropped on PC', 'Saved and pasted on the PC', 'File drop cancelled', 'Waiting for the PC app to accept…']) {
        expect(find.text(text), findsOneWidget);
      }
      expect(describeFileError('drop-stale-view'), 'The PC view changed. Drop the files again at the new spot.');
    });

    testWidgets('a large drop shows the web viewer card with Cancel, then Dismiss', (tester) async {
      Object? drop(String phase, bool terminal, {int bytes = 1048576, int saved = 0, String? error}) => contractState('session', (snapshot) {
            final session = snapshot['session']! as Map<String, Object?>;
            session['link'] = 'Live';
            session['secure'] = null;
            session['notice'] = null;
            (session['files']! as Map<String, Object?>)
              ..['drag'] = null
              ..['drop_progress'] = {
                'phase': phase,
                'terminal': terminal,
                'count': 2,
                'bytes': bytes,
                'total': 12582912,
                'saved': saved,
                'error': error,
              };
          });
      final running = await pumpApp(tester, drop('Sending', false));
      expect(find.text('Sending files to PC\u2026 8%'), findsOneWidget);
      expect(find.text('2 files \u00b7 1.0 MB of 12.0 MB'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pump();
      final done = await pumpApp(tester, drop('Done', true, bytes: 12582912));
      expect(find.text('Dropped on PC'), findsOneWidget);
      expect(find.text('2 files \u00b7 12.0 MB'), findsOneWidget);
      await tester.tap(find.text('Dismiss'));
      await tester.pump();
      expect(running.actions, [
        {'Files': 'CancelDrop'},
      ]);
      expect(done.actions, [
        {'Files': 'DismissDrop'},
      ]);
    });

    testWidgets('a drop the PC app did not take says where the files were saved, not that the drop failed', (tester) async {
      Object? drop(String phase, bool terminal, {int bytes = 12582912, int saved = 0, String? error}) => contractState('session', (snapshot) {
            final session = snapshot['session']! as Map<String, Object?>;
            session['link'] = 'Live';
            session['secure'] = null;
            session['notice'] = null;
            (session['files']! as Map<String, Object?>)
              ..['drag'] = null
              ..['drop_progress'] = {
                'phase': phase,
                'terminal': terminal,
                'count': 2,
                'bytes': bytes,
                'total': 12582912,
                'saved': saved,
                'error': error,
              };
          });
      await pumpApp(tester, drop('Saving', false, bytes: 6291456));
      expect(find.text('Saving on the PC\u2026 50%'), findsOneWidget);
      expect(find.textContaining("Couldn't"), findsNothing);
      await pumpApp(tester, drop('Saved', true, saved: 2));
      expect(find.text(r'Saved in Downloads\BubblePlay'), findsOneWidget);
      expect(find.text('The PC app did not take these files where you dropped them.'), findsOneWidget);
      expect(find.textContaining("Couldn't"), findsNothing);
      expect(find.textContaining('Try again'), findsNothing);
      // Some saved, some not: the reason of the ones that were not.
      await pumpApp(tester, drop('Failed', true, saved: 1, error: 'unreadable'));
      expect(find.text('Saved 1 of 2 files'), findsOneWidget);
      expect(find.text('The PC could not read the file.'), findsOneWidget);
      // None saved: the error stays.
      await pumpApp(tester, drop('Failed', true, error: 'unreadable'));
      expect(find.text("Couldn't drop files on PC"), findsOneWidget);
    });

    testWidgets('files dragged over the window show the veil in the web viewer words, and hide the card', (tester) async {
      Object? drag(String mode, int count) => contractState('session_dragging', (snapshot) {
            final files = (snapshot['session']! as Map<String, Object?>)['files']! as Map<String, Object?>;
            files['drag'] = {'mode': mode, 'count': count, 'x': 200.0, 'y': 100.0};
            // A large drop is on its way too; its card waits until the veil is gone.
            files['drop_progress'] = {'phase': 'Sending', 'terminal': false, 'count': 2, 'bytes': 1, 'total': 12582912, 'saved': 0, 'error': null};
          });
      await pumpApp(tester, drag('Save', 3));
      expect(find.text('Drop to send to the PC'), findsOneWidget);
      expect(find.text(r'Saved in Downloads\BubblePlay.'), findsOneWidget);
      expect(find.text('Cancel'), findsNothing);
      await pumpApp(tester, drag('Drop', 1));
      expect(find.text('Drop on PC here'), findsOneWidget);
      expect(find.text('1 file \u00b7 Release to send to this spot.'), findsOneWidget);
      await pumpApp(tester, drag('Blocked', 1));
      expect(find.text("Can't drop here yet"), findsOneWidget);
      expect(find.text('Wait for the PC stream to be ready, then drop again.'), findsOneWidget);
    });

    testWidgets('at phone width and large text every strip control is reachable by touch and keyboard', (tester) async {
      tester.platformDispatcher.textScaleFactorTestValue = 2.0;
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      final app = await openStrip(tester, filesState(), screen: Screen.phone);
      expect(tester.takeException(), isNull);
      // Touch: drag the strip along; the last control is then on screen and works.
      await tester.drag(find.byType(EdgeStrip), const Offset(-2000, 0));
      await tester.pumpAndSettle();
      await tester.tap(inStrip('Leave'));
      await tester.pump();
      expect(app.actions.last, 'Disconnect');
      // Keyboard: tabbing through the controls brings each into view.
      await tester.drag(find.byType(EdgeStrip), const Offset(2000, 0));
      await tester.pumpAndSettle();
      for (var i = 0; i < 40 && tester.getRect(inStrip('Leave')).right > Screen.phone.width; i++) {
        await tester.sendKeyEvent(LogicalKeyboardKey.tab);
        await tester.pumpAndSettle();
      }
      expect(tester.getRect(inStrip('Leave')).right, lessThanOrEqualTo(Screen.phone.width));
      expect(tester.takeException(), isNull);
    });

    test('a transfer no sealed result confirmed reads exactly "Not confirmed"', () {
      expect(describeFileError('not-confirmed'), 'Not confirmed');
    });

    test('error codes and sizes read as in the web viewer', () {
      expect(describeFileError('too-large'), 'Larger than 2 GB, the limit per file.');
      expect(describeFileError('no-peer'), 'The PC is not ready for files. Try again in a moment.');
      expect(describeFileError('odd'), 'Stopped (odd).');
      expect(describeFileError(null), 'Stopped.');
      expect([0, 1023, 1536, 3145728, 150 * 1048576].map(formatBytes), ['0 B', '1023 B', '1.5 KB', '3.0 MB', '150 MB']);
    });
  });

  group('controls that are not available', () {
    testWidgets('sound is not offered when there is nothing to mute', (tester) async {
      await openStrip(tester, contractState('session_placeholder'));
      expect(inStrip('Mute'), findsNothing);
      expect(inStrip('Unmute'), findsNothing);
    });

    testWidgets('Monitors does nothing with one or no monitor', (tester) async {
      final app = await openStrip(tester, contractState('session_placeholder'));
      await tester.tap(inStrip('Monitors'));
      await tester.pumpAndSettle();
      expect(find.byType(DisplayPicker), findsNothing);
      expect(app.actions, isEmpty);
    });

    testWidgets('Unmute sends SetAudio true when sound is off and can change', (tester) async {
      final state = contractState('session_placeholder', (snapshot) {
        final session = snapshot['session']! as Map<String, Object?>;
        session['audio'] = false;
        session['audio_controls_available'] = true;
      });
      final app = await openStrip(tester, state);
      await tester.tap(inStrip('Unmute'));
      await tester.pump();
      expect(app.actions.single, {'SetAudio': true});
    });
  });

  testWidgets('a phone echoes mode and sound changes', (tester) async {
    Object? state({required String mode, required bool audio}) => _plainSession((session) {
          session
            ..['mode'] = mode
            ..['audio'] = audio;
        });
    final app = await pumpApp(
      tester,
      state(mode: 'Work', audio: false),
      screen: Screen.phone,
      windows: false,
    );
    app.channel.push(state(mode: 'Game', audio: false));
    await tester.pumpAndSettle();
    expect(find.text('Game mode'), findsOneWidget);
    app.channel.push(state(mode: 'Work', audio: false));
    await tester.pumpAndSettle();
    expect(find.text('Work mode'), findsOneWidget);
    app.channel.push(state(mode: 'Work', audio: true));
    await tester.pumpAndSettle();
    expect(find.text('Sound on'), findsOneWidget);
    app.channel.push(state(mode: 'Work', audio: false));
    await tester.pumpAndSettle();
    expect(find.text('Sound off'), findsOneWidget);
  });

  group('the display picker', () {
    testWidgets('lists the monitors and picking one sends SetMonitor', (tester) async {
      final app = await openStrip(tester, contractState('session'));
      await tester.tap(inStrip('Monitors'));
      await tester.pumpAndSettle();
      expect(find.byType(DisplayPicker), findsOneWidget);
      expect(find.text('Display 2'), findsOneWidget);
      await tester.tap(find.text('Display 2'));
      await tester.pumpAndSettle();
      expect(app.actions.single, {'SetMonitor': 1});
      expect(find.byType(DisplayPicker), findsNothing);
    });

    testWidgets('Follow active window shows when the host offers it and sends SetFollowWindow', (tester) async {
      final app = await openStrip(tester, contractState('session'));
      await tester.tap(inStrip('Monitors'));
      await tester.pumpAndSettle();
      expect(find.text('Follow active window'), findsOneWidget);
      await tester.tap(find.byType(Toggle));
      await tester.pumpAndSettle();
      expect(app.actions.single, {'SetFollowWindow': false});
    });

    testWidgets('without host support there is no Follow row', (tester) async {
      final state = contractState('session', (snapshot) {
        (snapshot['session']! as Map<String, Object?>)['follow_window_available'] = false;
      });
      await openStrip(tester, state);
      await tester.tap(inStrip('Monitors'));
      await tester.pumpAndSettle();
      expect(find.text('Follow active window'), findsNothing);
    });
  });

  group('the connection', () {
    testWidgets('reconnecting shows one Reconnecting\u2026 banner whose Retry sends Retry on phone and Windows',
        (tester) async {
      for (final (screen, windows) in [(Screen.phone, false), (Screen.desktop, true)]) {
        final app = await pumpApp(
          tester,
          _plainSession((session) {
            session['link'] = {
              'Reconnecting': {'attempt': 2, 'secs': 4},
            };
          }),
          screen: screen,
          windows: windows,
        );
        expect(find.text('Reconnecting\u2026'), findsOneWidget, reason: '$screen');
        expect(find.byType(NoticeBanner), findsOneWidget, reason: '$screen');
        await tester.tap(find.byKey(const ValueKey('session-retry')));
        await tester.pump();
        expect(app.actions.single, 'Retry', reason: '$screen');
      }
    });

    testWidgets('a first connection shows its stage once in the picture and no banner', (tester) async {
      const stages = {
        'Relay': 'Connecting\u2026',
        'Pc': 'Waiting for the PC\u2026',
        'Video': 'Starting video\u2026',
      };
      for (final MapEntry(:key, :value) in stages.entries) {
        for (final (screen, windows) in [(Screen.phone, false), (Screen.desktop, true)]) {
          await pumpApp(
            tester,
            contractState('session_connecting', (snapshot) {
              final session = snapshot['session']! as Map<String, Object?>;
              session['link'] = {
                'Connecting': {'stage': key},
              };
            }),
            screen: screen,
            windows: windows,
          );
          expect(find.text(value), findsOneWidget, reason: '$key on $screen');
          expect(find.byType(NoticeBanner), findsNothing, reason: '$key on $screen');
        }
      }
    });
  });

  group('the shortcuts menu', () {
    testWidgets('lists the web chords, sends the picked one and closes', (tester) async {
      final app = await openStrip(tester, contractState('session'));
      await tester.tap(inStrip('Shortcuts'));
      await tester.pumpAndSettle();
      expect(find.text('Reopen closed tab'), findsOneWidget);
      expect(find.widgetWithText(KeyChord, 'Esc'), findsOneWidget);
      await tester.tap(find.text('Task Manager'));
      await tester.pumpAndSettle();
      expect(app.actions.single, {'SendShortcut': 'TaskManager'});
      expect(find.text('Task Manager'), findsNothing);
    });

    testWidgets('a phone sends from the platform list, in reach on the smallest screen', (tester) async {
      final keys = FakeSessionKeys();
      final app = await pumpApp(tester, _plainSession(), size: const Size(360, 480), windows: false, keys: keys);
      await tapControl(tester, 'keys');
      await tapControl(tester, 'shortcuts');
      // The sheet is over the Keys panel, which has an Enter of its own.
      await tester.ensureVisible(find.text('Enter').last);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Enter').last);
      await tester.pumpAndSettle();
      expect(keys.calls, ['shortcut 18']);
      expect(app.actions, isEmpty);
      expect(find.text('Task Manager'), findsNothing);
    });

    testWidgets('a sent shortcut echoes with its keys and goes away after its time', (tester) async {
      final app = await openStrip(tester, _plainSession());
      await tester.tap(inStrip('Shortcuts'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Reopen closed tab'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.text('Ctrl+Shift+T sent'), findsOneWidget);
      expect(app.actions.single, {'SendShortcut': 'ReopenTab'});
      await tester.pump(Motion.confirm);
      await tester.pump(Motion.fast + const Duration(milliseconds: 100));
      expect(find.text('Ctrl+Shift+T sent'), findsNothing);
    });
  });

  group('the settings', () {
    /// Opens Settings from the open strip and shows the stream metrics.
    Future<void> showMetrics(WidgetTester tester, Object? state) async {
      await openStrip(tester, state);
      await tester.tap(inStrip('Settings'));
      await tester.pumpAndSettle();
      final toggle = find.byKey(const ValueKey('session-diagnostics-toggle'));
      await tester.ensureVisible(toggle);
      await tester.pumpAndSettle();
      await tester.tap(toggle);
      await tester.pumpAndSettle();
    }

    testWidgets('Diagnostics shows the stream metrics', (tester) async {
      await showMetrics(tester, contractState('session'));
      expect(find.byType(MetricsPanel), findsOneWidget);
      expect(find.descendant(of: find.byType(MetricsPanel), matching: find.text('Stream')), findsOneWidget);
      expect(find.text('2560x1440'), findsOneWidget);
      expect(find.text('59.5 fps'), findsOneWidget);
      expect(find.text('18 ms'), findsOneWidget);
      expect(find.text('2.5 ms'), findsOneWidget);
      expect(find.text('WebRTC'), findsOneWidget);
      expect(find.text('H.264'), findsOneWidget);
      expect(find.text('Dropped'), findsOneWidget);
      // The client measures the bitrate itself; jitter and loss come with a WebRTC route.
      expect(find.text('24.5 Mbps'), findsOneWidget);
      expect(find.text('host->srflx'), findsOneWidget);
    });

    testWidgets('Quality shows the running preset and picking another sends SetQuality', (tester) async {
      final app = await openStrip(tester, contractState('session'));
      await tester.tap(inStrip('Settings'));
      await tester.pumpAndSettle();
      expect(find.text('Quality'), findsOneWidget);
      await tester.tap(find.text('Balanced'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Data Saver'));
      await tester.pumpAndSettle();
      expect(app.actions.single, {'SetQuality': 'Saver'});
    });

    testWidgets('empty values read as a dash', (tester) async {
      await showMetrics(tester, contractState('session_placeholder'));
      expect(find.text('-'), findsNWidgets(4));
    });
  });

  group('what the session says', () {
    testWidgets('shows one notice at a time, the first in order', (tester) async {
      final secure = {
        'kind': 'Uac',
        'view': true,
        'deny': false,
        'input': false,
        'deny_pending': false,
        'deny_error': null,
      };
      final notices = <(String, void Function(Map<String, Object?>), Finder)>[
        ('secure screen', (session) => session['secure'] = secure, find.text('Admin prompt open on the PC')),
        (
          'reconnecting',
          (session) => session['link'] = {
                'Reconnecting': {'attempt': 1, 'secs': 1},
              },
          find.text('Reconnecting\u2026'),
        ),
        (
          'session notice',
          (session) => session['notice'] = 'SecureDesktop',
          find.text('Secure screen open on the PC'),
        ),
        (
          'large drop',
          (session) {
            (session['files']! as Map)['drop_progress'] = {
              'phase': 'Sending',
              'terminal': false,
              'count': 2,
              'bytes': 1048576,
              'total': 12582912,
              'saved': 0,
              'error': null,
            };
          },
          find.text('Sending files to PC\u2026 8%'),
        ),
        (
          'file offer',
          (session) {
            (session['files']! as Map)['offer'] = {'count': 2, 'bytes': 3145728};
          },
          find.text('2 files from PC \u00b7 3.0 MB'),
        ),
        (
          'game hint',
          (session) {
            session['mode'] = 'Game';
            session['captured'] = true;
          },
          find.byKey(const ValueKey('session-game-hint')),
        ),
      ];
      for (var i = 0; i < notices.length; i++) {
        for (var j = i + 1; j < notices.length; j++) {
          final first = notices[i];
          final second = notices[j];
          await pumpApp(
            tester,
            _plainSession((session) {
              first.$2(session);
              second.$2(session);
            }),
            screen: Screen.phone,
            windows: false,
          );
          final reason = '${first.$1} before ${second.$1}';
          expect(first.$3, findsOneWidget, reason: reason);
          expect(second.$3, findsNothing, reason: reason);
          expect(find.byType(NoticeBanner), findsOneWidget, reason: reason);
        }
      }
    });

    testWidgets('AdminRequired says input is blocked until Admin mode is on', (tester) async {
      await pumpApp(tester, contractState('session_placeholder'));
      expect(
        find.text('This window needs Admin mode \u2014 turn it on at the PC'),
        findsOneWidget,
      );
    });

    testWidgets('an admin prompt says what the PC lets you do and Deny sends one action', (tester) async {
      final state = contractState('session', (snapshot) {
        final session = snapshot['session']! as Map<String, Object?>;
        session['secure'] = {
          'kind': 'Uac',
          'view': true,
          'deny': true,
          'input': false,
          'deny_pending': false,
          'deny_error': null,
        };
      });
      final app = await pumpApp(tester, state);
      expect(find.text('Admin prompt open on the PC'), findsOneWidget);
      expect(
        find.text('View only. Turn on Admin mode on the PC to approve prompts.'),
        findsOneWidget,
      );
      await tester.tap(find.text('Deny'));
      await tester.pump();
      expect(app.actions.single, 'DenySecurePrompt');
    });

    testWidgets('a locked PC offers no Deny and says you can sign in', (tester) async {
      final state = contractState('session', (snapshot) {
        final session = snapshot['session']! as Map<String, Object?>;
        session['secure'] = {
          'kind': 'Lock',
          'view': true,
          'deny': false,
          'input': true,
          'deny_pending': false,
          'deny_error': null,
        };
      });
      await pumpApp(tester, state);
      expect(find.text('PC is locked'), findsOneWidget);
      expect(find.text('You can sign in with the keyboard.'), findsOneWidget);
      expect(find.text('Deny'), findsNothing);
    });

    testWidgets('a host that sends no secure details keeps the plain notice', (tester) async {
      final state = contractState('session', (snapshot) {
        final session = snapshot['session']! as Map<String, Object?>;
        session['link'] = 'Live';
        session['secure'] = null;
      });
      await pumpApp(tester, state);
      expect(find.text('Secure screen open on the PC'), findsOneWidget);
    });

    testWidgets('a live session with no notice shows no banner', (tester) async {
      final state = contractState('session', (snapshot) {
        final session = snapshot['session']! as Map<String, Object?>;
        session['link'] = 'Live';
        session['notice'] = null;
        session['secure'] = null;
        session['mode'] = 'Work';
        (session['files']! as Map<String, Object?>)
          ..['drag'] = null
          ..['drop_progress'] = null;
      });
      await pumpApp(tester, state);
      expect(find.byType(NoticeBanner), findsNothing);
    });
  });
}
