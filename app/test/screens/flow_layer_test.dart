import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/app_controller.dart';
import 'package:bubbleplay_app/src/backend/fake_channel.dart';
import 'package:bubbleplay_app/src/screens/flow_layer.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' show EditableText, ValueKey;
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';

void main() {
  group('pairing over the PC list on desktop', () {
    testWidgets('pair_enter shows the link, the three fields and one Pair button', (tester) async {
      await pumpApp(tester, contractState('pair_enter'));
      expect(find.text('Add a PC'), findsWidgets);
      expect(find.text('Your PCs'), findsOneWidget);
      expect(find.byKey(const ValueKey('pair.link')), findsOneWidget);
      expect(find.text('PC ID'), findsOneWidget);
      expect(find.text('One-time code'), findsOneWidget);
      expect(find.text('Relay'), findsOneWidget);
      expect(find.text('Pair without a code'), findsNothing);
      expect(find.byKey(const ValueKey('pair.submit')), findsOneWidget);
      expect(
        find.descendant(of: find.byType(FlowLayer), matching: findAccentButtons),
        findsOneWidget,
      );
    });

    testWidgets('the relay is filled in from the last used PC', (tester) async {
      await pumpApp(tester, contractState('pair_enter'));
      final relay = find.descendant(
        of: find.byKey(const ValueKey('pair.relay')),
        matching: find.byType(EditableText),
      );
      expect(tester.widget<EditableText>(relay).controller.text, 'relay.example');
    });

    testWidgets('Pair stays disabled until the ID, the code and the relay are there', (tester) async {
      final app = await pumpApp(tester, contractState('pair_enter'));
      await tester.tap(find.byKey(const ValueKey('pair.submit')));
      await tester.pump();
      expect(app.actions, isEmpty);
    });

    testWidgets('Paste reads the clipboard when pressed, also for a link copied after the form opened', (tester) async {
      var clipboard = '';
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
        if (call.method == 'Clipboard.getData') return <String, Object?>{'text': clipboard};
        return null;
      });
      addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null));
      await pumpApp(tester, contractState('pair_enter'));

      await tester.tap(find.byKey(const ValueKey('pair.paste')));
      await tester.pumpAndSettle();
      expect(find.text('The clipboard holds no pairing link.'), findsOneWidget);

      clipboard = 'bubbleplay://pair?relay=https%3A%2F%2Frelay.example&pc=k7qx9m2pd4wh6r3t&code=70q1k9mxr1';
      await tester.tap(find.byKey(const ValueKey('pair.paste')));
      await tester.pumpAndSettle();
      expect(find.text('Link read'), findsOneWidget);
      expect(find.text('K7QX-9M2P-D4WH-6R3T'), findsWidgets);

      clipboard = 'hello';
      await tester.tap(find.byKey(const ValueKey('pair.paste')));
      await tester.pumpAndSettle();
      expect(find.text('This is not a BubblePlay pairing link.'), findsOneWidget);
    });

    // The attempt leaves the form and comes back with the core's error; what was typed must still be there.
    Future<TestApp> failedAttempt(WidgetTester tester, String error, String kind) async {
      final app = await pumpApp(tester, contractState('pair_enter'));
      await tester.enterText(find.byType(CodeField).first, '77vh7m568gjky12j');
      await tester.enterText(find.byType(CodeField).at(1), '70q1k9mxr1');
      await tester.enterText(
        find.descendant(of: find.byKey(const ValueKey('pair.relay')), matching: find.byType(EditableText)),
        'http://127.0.0.1:9',
      );
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('pair.submit')));
      await tester.pump();
      app.channel.push(contractState('pair_waiting'));
      await app.controller.refresh();
      await tester.pump(const Duration(milliseconds: 50));
      expect(find.byKey(const ValueKey('pair.relay')), findsNothing);
      app.channel.push(contractState('pair_enter', (state) {
        (state['flow'] as Map)['PairEnter'] = <String, Object?>{'error': error, 'error_kind': kind, 'remote': false};
      }));
      await app.controller.refresh();
      await tester.pumpAndSettle();
      return app;
    }

    bool hasFocus(WidgetTester tester, String key) => tester
        .widget<EditableText>(find.descendant(of: find.byKey(ValueKey(key)), matching: find.byType(EditableText)))
        .focusNode
        .hasFocus;

    testWidgets('an unreachable relay keeps the ID, the code and the relay, with Pair enabled', (tester) async {
      final app = await failedAttempt(tester, 'Some other wording for the same trouble.', 'RelayUnreachable');
      expect(find.text('77VH-7M56-8GJK-Y12J'), findsWidgets);
      expect(find.text('70Q1K-9MXR1'), findsOneWidget);
      expect(find.text('http://127.0.0.1:9'), findsOneWidget);
      expect(find.text('Pairing did not start'), findsOneWidget);
      expect(hasFocus(tester, 'pair.relay'), isTrue);
      await tester.tap(find.byKey(const ValueKey('pair.submit')));
      await tester.pump();
      expect(app.actions.length, 2, reason: 'Pair is enabled and sends the kept values again');
    });

    testWidgets('a refused code keeps the ID and the relay, clears the code and focuses it', (tester) async {
      await failedAttempt(tester, 'Reworded: the code was not good.', 'CodeRefused');
      expect(find.text('77VH-7M56-8GJK-Y12J'), findsWidgets);
      expect(find.text('http://127.0.0.1:9'), findsOneWidget);
      expect(find.text('70Q1K-9MXR1'), findsNothing);
      expect(hasFocus(tester, 'pair.code'), isTrue);
    });

    for (final (name, next) in [('success', 'pair_approved_pc'), ('closing the form', 'home')]) {
      testWidgets('the typed pairing values are kept while pairing runs and dropped on $name', (tester) async {
        final app = await failedAttempt(tester, 'x', 'RelayUnreachable');
        expect(app.controller.pairDraft, isNotNull);
        app.channel.push(contractState(next));
        await app.controller.refresh();
        expect(app.controller.pairDraft, isNull);
      });
    }

    testWidgets('a pasted lower-case PC ID and code are shown in upper case', (tester) async {
      await pumpApp(tester, contractState('pair_enter'));
      await tester.enterText(find.byType(CodeField).first, '77vh7m568gjky12j');
      await tester.enterText(find.byType(CodeField).at(1), '70q1k9mxr1');
      await tester.pump();
      expect(find.text('77VH-7M56-8GJK-Y12J'), findsWidgets);
      expect(find.text('70Q1K-9MXR1'), findsOneWidget);
    });

    testWidgets('turning the phone keeps what was typed and the focus', (tester) async {
      await pumpApp(tester, contractState('pair_enter'), size: const Size(390, 780), windows: false);
      await tester.enterText(find.byType(CodeField).first, '77vh7m568gjky12j');
      await tester.enterText(find.byType(CodeField).at(1), '70q1k');
      await tester.pump();
      expect(hasFocus(tester, 'pair.code'), isTrue);
      for (final size in const [Size(780, 390), Size(360, 480)]) {
        tester.view.physicalSize = size;
        await tester.pumpAndSettle();
        expect(find.text('77VH-7M56-8GJK-Y12J'), findsWidgets, reason: '$size');
        expect(find.text('70Q1K'), findsWidgets, reason: '$size');
        expect(hasFocus(tester, 'pair.code'), isTrue, reason: '$size');
      }
    });

    testWidgets('Pair sends the PC ID, the code and the relay in the core form', (tester) async {
      final app = await pumpApp(tester, contractState('pair_enter'));
      await tester.enterText(find.byType(CodeField).first, '77vh7m568gjky12j');
      await tester.enterText(find.byType(CodeField).at(1), '70q1k9mxr1');
      await tester.enterText(
        find.descendant(
          of: find.byKey(const ValueKey('pair.relay')),
          matching: find.byType(EditableText),
        ),
        'wss://relay.example/host-ws',
      );
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('pair.submit')));
      await tester.pump();
      expect(app.actions.single, {
        'SubmitPairing': {
          'link': null,
          'pc_id': '77VH-7M56-8GJK-Y12J',
          'code': '70Q1K-9MXR1',
          'relay': 'https://relay.example',
        },
      });
    });

    testWidgets('a refused relay shows why and sends nothing', (tester) async {
      final app = await pumpApp(tester, contractState('pair_enter'));
      await tester.enterText(find.byType(CodeField).first, '77vh7m568gjky12j');
      await tester.enterText(find.byType(CodeField).at(1), '70q1k9mxr1');
      await tester.enterText(
        find.descendant(
          of: find.byKey(const ValueKey('pair.relay')),
          matching: find.byType(EditableText),
        ),
        'http://relay.example',
      );
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('pair.submit')));
      await tester.pump();
      expect(find.text('Relay address'), findsOneWidget);
      expect(app.actions, isEmpty);
    });

    testWidgets('pasting a link fills the fields and leaves them editable', (tester) async {
      final app = await pumpApp(tester, contractState('pair_enter'));
      await tester.enterText(
        find.descendant(
          of: find.byKey(const ValueKey('pair.link')),
          matching: find.byType(EditableText),
        ),
        'bubbleplay://pair?relay=https%3A%2F%2Fother.example&pc=k7qx9m2pd4wh6r3t&code=70q1k9mxr1',
      );
      await tester.pump();
      expect(find.text('Link read'), findsOneWidget);
      expect(find.text('K7QX-9M2P-D4WH-6R3T'), findsOneWidget);
      expect(find.text('70Q1K-9MXR1'), findsOneWidget);
      expect(find.text('other.example'), findsOneWidget);
      // The fields stay editable: the relay is changed after the paste and that is what is sent.
      await tester.enterText(
        find.descendant(
          of: find.byKey(const ValueKey('pair.relay')),
          matching: find.byType(EditableText),
        ),
        'third.example',
      );
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('pair.submit')));
      await tester.pump();
      expect(app.actions.single, {
        'SubmitPairing': {
          'link': null,
          'pc_id': 'K7QX-9M2P-D4WH-6R3T',
          'code': '70Q1K-9MXR1',
          'relay': 'https://third.example',
        },
      });
    });

    testWidgets('a link with a bad part shows the error and fills nothing', (tester) async {
      await pumpApp(tester, contractState('pair_enter'));
      await tester.enterText(
        find.descendant(
          of: find.byKey(const ValueKey('pair.link')),
          matching: find.byType(EditableText),
        ),
        'bubbleplay://pair?relay=https%3A%2F%2Frelay.example&pc=K7QX&code=70Q1K9MXR1',
      );
      await tester.pump();
      expect(find.text('Link not read'), findsOneWidget);
      expect(find.text('The PC ID in the link is not valid.'), findsOneWidget);
      expect(find.text('Link read'), findsNothing);
    });

    testWidgets('a code the PC no longer accepts shows the error of the core', (tester) async {
      await pumpApp(tester, contractState('pair_enter_remote_error'));
      expect(find.text('Pairing did not start'), findsOneWidget);
      expect(find.text('Remote pairing is not available in this version.'), findsOneWidget);
    });

    testWidgets('Cancel sends CancelFlow', (tester) async {
      final app = await pumpApp(tester, contractState('pair_enter'));
      await tester.tap(find.byKey(const ValueKey('pair.cancel')));
      await tester.pump();
      expect(app.actions.single, 'CancelFlow');
    });

    testWidgets('Escape sends CancelFlow', (tester) async {
      final app = await pumpApp(tester, contractState('pair_enter'));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(app.actions.single, 'CancelFlow');
    });

    testWidgets('pair_waiting shows the number to compare and can be cancelled', (tester) async {
      final app = await pumpApp(tester, contractState('pair_waiting'));
      expect(find.text('Compare the number'), findsOneWidget);
      expect(find.text('Studio'), findsWidgets);
      expect(find.text('77VH-7M56-8GJK-Y12J'), findsWidgets);
      expect(find.text('482  913'), findsOneWidget);
      expect(
        find.text('If the PC shows the same number, approve it there.'),
        findsOneWidget,
      );
      expect(find.text('42 s'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pump();
      expect(app.actions.single, 'CancelFlow');
    });

    testWidgets('a pairing with no number yet shows Connecting, not a number', (tester) async {
      await pumpApp(
        tester,
        contractState('pair_waiting', (state) {
          final flow = (state['flow'] as Map)['PairConfirm'] as Map;
          flow['number'] = 0;
          flow['waiting_secs'] = 0;
        }),
      );
      expect(find.text('Connecting…'), findsOneWidget);
      expect(find.text('000  000'), findsNothing);
      expect(
        find.text('If the PC shows the same number, approve it there.'),
        findsNothing,
      );
      expect(find.text('Compare the number'), findsNothing);
      expect(find.text('Connecting'), findsOneWidget);
    });

    testWidgets('a waiting pairing reads a fresh snapshot every second', (tester) async {
      final channel = _CountingChannel(contractState('pair_waiting'));
      final controller = AppController(channel);
      await controller.refresh();
      final before = channel.reads;
      await tester.pump(const Duration(seconds: 3));
      expect(channel.reads, greaterThanOrEqualTo(before + 3));
      controller.dispose();
    });

    testWidgets('pair_approved_pc says the PC approved it', (tester) async {
      final app = await pumpApp(tester, contractState('pair_approved_pc'));
      expect(find.text('Paired'), findsOneWidget);
      expect(find.text('Approved at the PC.'), findsOneWidget);
      await tester.tap(find.text('Done'));
      await tester.pump();
      expect(app.actions.single, 'CancelFlow');
    });

    testWidgets('pair_approved_device names the device that approved it', (tester) async {
      final app = await pumpApp(tester, contractState('pair_approved_device'));
      expect(find.text('Paired'), findsOneWidget);
      expect(find.text('Approved by Laptop.'), findsOneWidget);
      await tester.tap(find.text('Done'));
      await tester.pump();
      expect(app.actions.single, 'CancelFlow');
    });

    for (final (fixture, title, message) in [
      ('pair_denied', 'Pairing denied', 'Denied at the PC.'),
      ('pair_timed_out', 'Pairing timed out', 'Nobody answered.'),
      (
        'pair_cancelled',
        'Pairing closed',
        'The pairing window on the PC was closed.',
      ),
    ]) {
      testWidgets('$fixture offers Pair again', (tester) async {
        final app = await pumpApp(tester, contractState(fixture));
        expect(find.text(title), findsOneWidget);
        expect(find.text(message), findsOneWidget);
        expect(find.text('482  913'), findsNothing);
        expect(find.text('Close'), findsOneWidget);
        await tester.tap(find.text('Pair again'));
        await tester.pump();
        expect(app.actions.single, 'StartPairing');
      });
    }

    // Every outcome has its own title and words; only the causes another connect can cure offer Retry.
    for (final (fixture, title, message, retry) in [
      ('failed_offline', 'PC not reachable', 'The PC did not answer', true),
      ('failed_relay', 'Could not connect', 'The relay could not be reached', true),
      ('failed_decoder', 'Could not connect', 'No hardware decoder for hevc', false),
      ('failed_key_locked', 'Could not connect', "This device's key is locked", false),
      (
        'failed_key_changed',
        'PC key changed',
        'Studio answered with a different key',
        false,
      ),
      ('failed_no_first_frame', 'Could not connect', 'sent no video', true),
      ('failed_other', 'Could not connect', 'relay refused the session (HTTP 403)', true),
      ('failed_ended', 'Disconnected', 'The PC removed this device.', true),
    ]) {
      testWidgets('a failed connect, $fixture, says its own cause', (tester) async {
        final app = await pumpApp(tester, contractState(fixture));
        expect(find.text(title), findsOneWidget);
        expect(find.textContaining(message), findsOneWidget);
        if (fixture != 'failed_offline') expect(find.textContaining('not reachable'), findsNothing);
        expect(find.text('Retry'), retry ? findsOneWidget : findsNothing);
        await tester.tap(find.text(retry ? 'Retry' : 'Back'));
        await tester.pump();
        expect(app.actions.single, retry ? 'Retry' : 'CancelFlow');
      });
    }

    testWidgets('a refused connect says so, offers Retry and pairing again', (
      tester,
    ) async {
      final app = await pumpApp(tester, contractState('refused'));
      expect(find.text('Not admitted'), findsOneWidget);
      expect(
        find.text(
          'Studio no longer accepts this device. If it was removed on the PC, pair again.',
        ),
        findsOneWidget,
      );
      expect(find.textContaining('streaming'), findsNothing);
      expect(find.text('Pair again'), findsOneWidget);
      await tester.tap(find.text('Retry'));
      await tester.pump();
      expect(app.actions.single, {
        'Connect': {'pc_id': '77VH-7M56-8GJK-Y12J'},
      });
    });

    testWidgets('Pair again forgets the PC, then starts pairing', (
      tester,
    ) async {
      for (final fixture in ['refused', 'failed_key_changed']) {
        final app = await pumpApp(tester, contractState(fixture));
        await tester.tap(find.text('Pair again'));
        await tester.pumpAndSettle();
        expect(find.text('Pair Studio again?'), findsOneWidget, reason: fixture);
        expect(
          find.text('This device forgets it first. Pairing needs a new code from the PC.'),
          findsOneWidget,
          reason: fixture,
        );
        await tester.tap(find.byKey(const ValueKey('confirm-ok')));
        await tester.pumpAndSettle();
        expect(
          app.actions,
          [
            {
              'Forget': {'pc_id': '77VH-7M56-8GJK-Y12J'},
            },
            'StartPairing',
          ],
          reason: fixture,
        );
      }
    });

    testWidgets('Pair again sends nothing when the dialog is cancelled', (
      tester,
    ) async {
      final app = await pumpApp(tester, contractState('refused'));
      await tester.tap(find.text('Pair again'));
      await tester.pumpAndSettle();
      expect(find.text('Pair Studio again?'), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('confirm-cancel')));
      await tester.pumpAndSettle();
      expect(app.actions, isEmpty);
    });

    testWidgets('an ask-first connect waits, and Cancel stops it', (tester) async {
      final app = await pumpApp(tester, contractState('approval'));
      expect(
        find.text('Allow this device on the PC to continue.'),
        findsOneWidget,
      );
      expect(
        find.descendant(of: find.byType(FlowLayer), matching: find.text('Studio')),
        findsOneWidget,
      );
      expect(find.text('Retry'), findsNothing);
      await tester.tap(find.text('Cancel'));
      await tester.pump();
      expect(app.actions.single, 'CancelFlow');
    });

    // A PC that said no and a PC nobody answered for are two outcomes with their own words; both retry.
    for (final (fixture, title) in [
      ('approval_denied', 'Denied at the PC.'),
      ('approval_timed_out', 'Nobody at the PC answered.'),
    ]) {
      testWidgets('an ask-first connect that ended, $fixture, says so and offers Retry', (
        tester,
      ) async {
        final app = await pumpApp(tester, contractState(fixture));
        expect(find.text(title), findsOneWidget);
        expect(
          find.text('Allow this device on the PC to continue.'),
          findsNothing,
        );
        await tester.tap(find.text('Retry'));
        await tester.pump();
        expect(app.actions.single, 'Retry');
      });
    }
  });

  group('pairing on a phone', () {
    testWidgets('the input takes the screen and Pair sends what was typed', (tester) async {
      final app = await pumpApp(
        tester,
        contractState('pair_enter'),
        screen: Screen.phone,
        windows: false,
      );
      expect(find.text('Add a PC'), findsOneWidget);
      expect(find.text('One-time code'), findsOneWidget);
      expect(find.text('Cancel'), findsNothing);
      await tester.enterText(find.byType(CodeField).first, '77vh7m568gjky12j');
      await tester.enterText(find.byType(CodeField).at(1), '70q1k9mxr1');
      await tester.pump();
      expect(find.text('77VH-7M56-8GJK-Y12J'), findsWidgets);
      await tester.ensureVisible(find.byKey(const ValueKey('pair.submit')));
      await tester.tap(find.byKey(const ValueKey('pair.submit')));
      await tester.pump();
      expect(app.actions.single, {
        'SubmitPairing': {
          'link': null,
          'pc_id': '77VH-7M56-8GJK-Y12J',
          'code': '70Q1K-9MXR1',
          'relay': 'https://relay.example',
        },
      });
    });

    testWidgets('the back arrow cancels the flow', (tester) async {
      final app = await pumpApp(
        tester,
        contractState('pair_waiting'),
        screen: Screen.phone,
        windows: false,
      );
      expect(find.text('Compare the number'), findsOneWidget);
      expect(find.text('482  913'), findsOneWidget);
      expect(find.text('Cancel'), findsNothing);
      await tester.tap(
        find.descendant(
          of: find.byType(FlowLayer),
          matching: find.byWidgetPredicate((w) => w is Button && w.label == null),
        ),
      );
      await tester.pump();
      expect(app.actions.single, 'CancelFlow');
    });

    testWidgets('the closing button on a finished wait cancels the flow', (tester) async {
      final app = await pumpApp(
        tester,
        contractState('pair_approved_pc'),
        screen: Screen.phone,
        windows: false,
      );
      expect(find.text('Paired'), findsOneWidget);
      await tester.tap(find.text('Done'));
      await tester.pump();
      expect(app.actions.single, 'CancelFlow');
    });

    testWidgets('the phone shows the title once', (tester) async {
      await pumpApp(
        tester,
        contractState('pair_waiting'),
        screen: Screen.phone,
        windows: false,
      );
      expect(find.text('Compare the number'), findsOneWidget);
    });
  });
}

/// A core that counts how often its snapshot is read.
class _CountingChannel extends FakeChannel {
  _CountingChannel(super.state);

  int reads = 0;

  @override
  Future<String> snapshot() {
    reads++;
    return super.snapshot();
  }
}
