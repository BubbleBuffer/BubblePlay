import 'dart:convert';

import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/session/phone_settings.dart';
import 'package:bubbleplay_app/src/session/stream_covers.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';
import 'stream_video_test.dart' show RecordingStream;

/// One dark pixel.
final _pixel = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
);

const _small = Size(360, 480);

/// Turns the phone.
Future<void> _turn(WidgetTester tester) async {
  tester.view.physicalSize = tester.view.physicalSize.flipped;
  await tester.pumpAndSettle();
}

Future<void> _tapKey(WidgetTester tester, String key) async {
  final target = find.byKey(ValueKey(key));
  await tester.ensureVisible(target);
  await tester.pumpAndSettle();
  await tester.tap(target);
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('a session changes the phone settings on the smallest screen, and turning it keeps the place',
      (tester) async {
    final settings = FakePhoneSettings(
      const PhoneSettingsState(startFullscreen: true, defaultMonitorName: 'Projector'),
    )..reconnects = true;
    final app = await pumpApp(
      tester,
      contractState('session', (state) => (state['settings']! as Map)['default_monitor'] = 'gone'),
      size: _small,
      windows: false,
      phoneSettings: settings,
    );
    await tester.tap(find.byType(EdgeTab));
    await tester.pumpAndSettle();
    await _tapKey(tester, 'session-settings');
    await _tapKey(tester, 'phone-stay-connected');
    await _tapKey(tester, 'phone-keep-screen-on');
    await _tapKey(tester, 'phone-start-fullscreen');
    expect(settings.state.value.stayConnected, isFalse);
    expect(settings.state.value.keepScreenOn, isFalse);
    expect(settings.state.value.startFullscreen, isFalse);
    expect(find.text('Projector'), findsOneWidget, reason: 'the PC does not list the saved monitor');

    final place = Scrollable.of(tester.element(find.text('Keep screen on'))).position;
    final before = place.pixels;
    expect(before, greaterThan(0));
    await _turn(tester);
    await _turn(tester);
    expect(Scrollable.of(tester.element(find.text('Keep screen on'))).position.pixels, before);

    await _tapKey(tester, 'session-default-monitor');
    await tester.tap(find.text("Host's choice").last);
    await tester.pumpAndSettle();
    expect(app.actions.last, {'SetDefaultMonitor': null});

    await _tapKey(tester, 'phone-codec');
    await tester.tap(find.text('H.264').last);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(settings.state.value.codec, StreamCodec.h264);
    expect(find.text('Reconnecting with the new codec\u2026'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  group('the passphrase of the key', () {
    Finder field(int index) => find.byType(EditableText).at(index);
    String text(WidgetTester tester, int index) => tester.widget<EditableText>(field(index)).controller.text;

    testWidgets('takes the old one, two equal new ones, and keeps what is typed when the phone turns', (tester) async {
      final passphrase = FakeKeyPassphrase('old');
      await pumpApp(tester, contractState('home'), size: _small, windows: false, passphrase: passphrase);
      await tester.tap(find.text('Settings'));
      await tester.pumpAndSettle();
      await _tapKey(tester, 'key-passphrase');
      await tester.enterText(field(0), 'wrong');
      await tester.enterText(field(1), 'new');
      await tester.enterText(field(2), 'other');
      await _turn(tester);
      expect([for (var i = 0; i < 3; i++) text(tester, i)], ['wrong', 'new', 'other']);
      expect(tester.widget<EditableText>(field(2)).focusNode.hasFocus, isTrue);

      Future<void> save() async {
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.text('Save'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Save'));
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 400));
      }

      await save();
      expect(find.text('The two passphrases do not match.'), findsOneWidget);
      await tester.enterText(field(2), 'new');
      await save();
      expect(find.text('That passphrase did not open the key.'), findsOneWidget);
      expect(passphrase.now, 'old');
      await tester.enterText(field(0), 'old');
      await save();
      expect(passphrase.now, 'new');
      expect(find.text('Passphrase changed'), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('is only removed with the old one, and a key that has one leaves under it', (tester) async {
      final passphrase = FakeKeyPassphrase('old');
      final app = await pumpApp(tester, contractState('home'), screen: Screen.phone, windows: false, passphrase: passphrase);
      await tester.tap(find.text('Settings'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Export'));
      await tester.pumpAndSettle();
      expect(find.text('Key file passphrase'), findsNothing);
      expect(app.channel.exportPassphrases, [null]);

      await _tapKey(tester, 'key-passphrase');
      await tester.tap(find.text('Remove passphrase'));
      await tester.pumpAndSettle();
      expect(passphrase.now, 'old', reason: 'the old one is not typed yet');
      await tester.enterText(field(0), 'old');
      await tester.pump();
      await tester.tap(find.text('Remove passphrase'));
      await tester.pumpAndSettle();
      expect(passphrase.now, isNull);
      expect(find.widgetWithText(Button, 'Set'), findsOneWidget);
    });
  });

  testWidgets('the last frame stands over the video until it is live again', (tester) async {
    final covers = FakeStreamCovers();
    await pumpApp(
      tester,
      // The phone's decoder always has the whole picture.
      contractState('session', (state) => (state['session'] as Map)['crop'] = null),
      screen: Screen.phone,
      windows: false,
      stream: RecordingStream()..texture = 1,
      covers: covers,
    );
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump();
    final image = MemoryImage(_pixel);
    final label = find.text('Reconnecting\u2026');
    covers.frozen.value = FrozenPicture(image);
    await tester.pump();
    expect(tester.getSize(find.byType(Image)), tester.getSize(find.byType(Texture)));
    expect(label, findsOneWidget);
    covers.frozen.value = FrozenPicture(image, waiting: false);
    await tester.pump();
    expect(label, findsNothing);
    covers.frozen.value = null;
    await tester.pump();
    expect(find.byType(Image), findsOneWidget, reason: 'it fades');
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(find.byType(Image), findsNothing);
  });

  testWidgets('a picture that is taken away before it is decoded never shows', (tester) async {
    final covers = MethodStreamCovers();
    Future<void> send(Uint8List? jpeg) => tester.binding.defaultBinaryMessenger.handlePlatformMessage(
          'bubbleplay/covers',
          const StandardMethodCodec().encodeMethodCall(MethodCall('frozen', {'jpeg': jpeg, 'waiting': true})),
          (_) {},
        );
    final seen = <bool>[];
    covers.frozen.addListener(() => seen.add(covers.frozen.value != null));
    await tester.runAsync(() async {
      await send(_pixel);
      await send(null);
      await Future<void>.delayed(const Duration(milliseconds: 200));
      expect(seen, isEmpty);
      await send(_pixel);
      while (covers.frozen.value == null) {
        await Future<void>.delayed(const Duration(milliseconds: 10));
      }
      await send(null);
    });
    expect(seen, [true, false]);
  });
}
