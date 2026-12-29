import 'package:bubbleplay_app/src/devices/devices_model.dart';
import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/screens/this_pc_pairing.dart';
import 'package:bubbleplay_app/src/screens/this_pc_pane.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' show CustomPaint, ValueKey;
import 'package:flutter_test/flutter_test.dart';

import '../support/devices_fixtures.dart';
import '../support/harness.dart';

void main() {
  group('This PC without a pipe', () {
    testWidgets('says Not connected and offers nothing', (tester) async {
      await pumpApp(tester, contractState('home'));
      expect(find.text('Not connected'), findsOneWidget);
      expect(
        find.text(
          'The BubblePlay host is not running on this PC, so other devices cannot connect to it.',
        ),
        findsOneWidget,
      );
      expect(find.text('Pair'), findsNothing);
    });
  });

  group('This PC connected', () {
    testWidgets('shows the PC ID, the relay and the allowed devices', (tester) async {
      await pumpThisPc(tester, connectedHost());
      expect(find.text('Atelier'), findsWidgets);
      expect(find.text('Relay online'), findsWidgets);
      expect(find.text('K7QX-9M2P-D4WH-6R3T'), findsOneWidget);
      expect(find.text('relay.example'), findsOneWidget);
      expect(find.text('Allowed devices'), findsOneWidget);
      expect(find.text('Pixel 8'), findsOneWidget);
      expect(find.text('Connected'), findsOneWidget);
      expect(find.text('Last seen 3 h ago'), findsOneWidget);
      expect(find.text('Never seen'), findsOneWidget);
      expect(find.text('Revoke'), findsNWidgets(3));
      expect(find.text('Pair'), findsOneWidget);
      // The accent action is Connect on the other side.
      expect(
        find.descendant(of: find.byType(ThisPcPane), matching: findAccentButtons),
        findsNothing,
      );
    });

    testWidgets('Ask first shows each row\'s access and sends setAccess with the new value', (
      tester,
    ) async {
      final app = await pumpThisPc(tester, [
        ...connectedHost(),
        {
          'type': 'list',
          'devices': [
            {'id': 'B7QK-2M9X-H4PD-R8TN', 'name': 'Pixel 8', 'lastSeen': null, 'connected': false},
            {'id': '3FWD-8NCH-QX2J-V6LA', 'name': 'Surface Go', 'lastSeen': null, 'connected': false, 'access': 'ask'},
            // A value this app does not know reads as ask, as on the host.
            {'id': 'M2ZT-5PRE-9KGY-C4HW', 'name': 'Old tablet', 'lastSeen': null, 'connected': false, 'access': 'later'},
          ],
        },
      ]);
      expect(find.text('Ask first'), findsNWidgets(3));
      bool on(String id) =>
          tester.widget<Toggle>(find.byKey(ValueKey('this-pc.ask-first.$id'))).value;
      expect([on('B7QK-2M9X-H4PD-R8TN'), on('3FWD-8NCH-QX2J-V6LA'), on('M2ZT-5PRE-9KGY-C4HW')], [false, true, true]);

      await tester.tap(find.byKey(const ValueKey('this-pc.ask-first.B7QK-2M9X-H4PD-R8TN')));
      await tester.tap(find.byKey(const ValueKey('this-pc.ask-first.3FWD-8NCH-QX2J-V6LA')));
      await tester.pump();
      expect(app.sent, [
        {'type': 'setAccess', 'id': 'B7QK-2M9X-H4PD-R8TN', 'access': 'ask'},
        {'type': 'setAccess', 'id': '3FWD-8NCH-QX2J-V6LA', 'access': 'open'},
      ]);
      // The row follows the host's next list, not the tap.
      expect([on('B7QK-2M9X-H4PD-R8TN'), on('3FWD-8NCH-QX2J-V6LA')], [false, true]);
    });

    testWidgets('without the relay no pairing starts, and the page and the dialog say why', (
      tester,
    ) async {
      const reason = 'Pairing needs the relay, which is offline.';
      final app = await pumpThisPc(tester, connectedHost(relayOnline: false));
      expect(find.text('Relay offline'), findsWidgets);
      expect(find.text(reason), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('this-pc.let-connect')));
      await tester.pump(const Duration(milliseconds: 500));
      expect(app.sent, isEmpty);

      app.channel.emit({'type': 'relay', 'online': true});
      await tester.pump();
      expect(find.text(reason), findsNothing);
      app.channel.emit({'type': 'pairStopped'});
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      app.channel.emit({'type': 'relay', 'online': false});
      await tester.pump();
      expect(find.text(reason), findsNWidgets(2));
      await tester.tap(find.text('Retry'));
      await tester.pump();
      expect(app.sent, isEmpty);

      app.channel.emit({'type': 'relay', 'online': true});
      await tester.pump();
      await tester.tap(find.text('Retry'));
      await tester.pump();
      expect(app.sent.single, {'type': 'startPairing'});
    });

    testWidgets('a newly paired device is marked New', (tester) async {
      await pumpThisPc(tester, newlyPaired());
      await tester.tap(find.text('Done'));
      await tester.pumpAndSettle();
      final row = find.byKey(const ValueKey('47Z3-3QX1-AJH6-2RKB'));
      expect(find.text('New'), findsOneWidget);
      expect(find.descendant(of: row, matching: find.text('New')), findsOneWidget);
    });

    testWidgets('Pair starts pairing and opens the dialog', (tester) async {
      final app = await pumpThisPc(tester, connectedHost());
      await tester.tap(find.byKey(const ValueKey('this-pc.let-connect')));
      await tester.pump(const Duration(milliseconds: 500));
      expect(app.sent, [
        {'type': 'startPairing'},
      ]);
      expect(find.text('Getting a code'), findsOneWidget);
    });

    testWidgets('an empty list says so', (tester) async {
      await pumpThisPc(tester, [
        {'type': 'connected'},
        helloMsg(),
        {'type': 'list', 'devices': <Object?>[]},
      ]);
      expect(find.text('No devices yet'), findsOneWidget);
    });

    testWidgets('a failed save after Allow closes the dialog and shows no raw text', (tester) async {
      final app = await pumpThisPc(tester, [...connectedHost(), pairRequestMsg()]);
      app.channel.emit({'type': 'pairFailed'});
      app.channel.emit({'type': 'saveError', 'message': r'C:\secret\trusted.json: disk full'});
      await tester.pumpAndSettle();
      expect(find.text('Pairing failed'), findsNothing);
      expect(find.text('Could not save the device list'), findsOneWidget);
      expect(find.text('Nothing changed. Try again.'), findsOneWidget);
      expect(find.textContaining('secret'), findsNothing);
      expect(find.textContaining('disk full'), findsNothing);
    });
  });

  group('This PC pairing', () {
    testWidgets('open pairing shows the code, QR, countdown and Cancel in a dialog', (tester) async {
      final app = await pumpThisPc(tester, [...connectedHost(), pairWaitingMsg()]);
      expect(find.text('70Q1K-9MXR1'), findsOneWidget);
      expect(find.text('Expires in 4:32'), findsOneWidget);
      expect(find.text('Copy link'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pump(const Duration(milliseconds: 500));
      expect(app.sent.single, {'type': 'cancelPairing'});
      expect(find.text('70Q1K-9MXR1'), findsNothing);
    });

    testWidgets('Copy link copies the link the QR code carries', (tester) async {
      String? copied;
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (
        call,
      ) async {
        if (call.method == 'Clipboard.setData') {
          copied = (call.arguments as Map)['text'] as String?;
        }
        return null;
      });
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      await pumpThisPc(tester, [...connectedHost(), pairWaitingMsg()]);
      await tester.tap(find.byKey(const ValueKey('this-pc.copy-link')));
      await tester.pump();
      final qr = tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((paint) => paint.painter)
          .whereType<QrPainter>()
          .single;
      expect(copied, qr.data);
      // The link names the relay as well as the PC and the code.
      expect(copied, contains('relay=https%3A%2F%2Frelay.example'));
      expect(copied, contains('code=70Q1K9MXR1'));
    });

    testWidgets('the countdown redraws every second', (tester) async {
      await pumpThisPc(tester, [...connectedHost(), pairWaitingMsg()]);
      await tester.pump(const Duration(seconds: 1));
      expect(find.textContaining('Expires in'), findsOneWidget);
    });

    testWidgets('a request shows the number; Allow and Deny send the id', (tester) async {
      final app = await pumpThisPc(
        tester,
        [...connectedHost(), pairWaitingMsg(), pairRequestMsg()],
      );
      expect(find.text('Galaxy Tab wants to pair'), findsOneWidget);
      expect(find.text('482  913'), findsOneWidget);
      await tester.tap(find.text('Allow'));
      await tester.pump();
      await tester.tap(find.text('Deny'));
      await tester.pump(const Duration(milliseconds: 500));
      expect(app.sent, [
        {'type': 'allow', 'id': '47Z3-3QX1-AJH6-2RKB'},
        {'type': 'deny', 'id': '47Z3-3QX1-AJH6-2RKB'},
      ]);
    });

    testWidgets('Deny comes before Allow', (tester) async {
      await pumpThisPc(tester, [...connectedHost(), pairRequestMsg()]);
      expect(
        tester.getTopLeft(find.text('Deny')).dx,
        lessThan(tester.getTopLeft(find.text('Allow')).dx),
      );
    });

    testWidgets('done says who paired and Done closes it', (tester) async {
      final app = await pumpThisPc(tester, [
        ...connectedHost(),
        {'type': 'pairDone', 'id': '47Z3-3QX1-AJH6-2RKB', 'name': 'Galaxy Tab'},
      ]);
      expect(find.text('Paired with Galaxy Tab'), findsOneWidget);
      await tester.tap(find.text('Done'));
      await tester.pump(const Duration(milliseconds: 500));
      await tester.pump(const Duration(seconds: 1));
      expect(find.text('Paired with Galaxy Tab'), findsNothing);
      expect(find.text('Pair'), findsOneWidget);
      expect(app.sent, isEmpty);
    });

    for (final (type, title) in [
      ('pairDenied', 'Pairing denied'),
      ('pairFailed', 'Pairing failed'),
      ('pairExpired', 'Code expired'),
      ('pairStopped', 'Pairing stopped'),
    ]) {
      testWidgets('$type says $title and offers a new attempt', (tester) async {
        final app = await pumpThisPc(tester, [
          ...connectedHost(),
          {'type': type},
        ]);
        expect(find.text(title), findsOneWidget);
        await tester.tap(find.text('Retry'));
        await tester.pump();
        expect(app.sent.single, {'type': 'startPairing'});
      });
    }
  });

  group('This PC revoke', () {
    testWidgets('asks first, naming the device, and Cancel sends nothing', (tester) async {
      final app = await pumpThisPc(tester, connectedHost());
      await tester.tap(find.text('Revoke').first);
      await tester.pumpAndSettle();
      expect(find.text('Revoke Pixel 8?'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(app.sent, isEmpty);
    });

    testWidgets('confirming sends revoke with the id', (tester) async {
      final app = await pumpThisPc(tester, connectedHost());
      await tester.tap(find.text('Revoke').at(1));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Revoke').last);
      await tester.pumpAndSettle();
      expect(app.sent, [
        {'type': 'revoke', 'id': '3FWD-8NCH-QX2J-V6LA'},
      ]);
    });
  });

  group('This PC device IDs', () {
    const first = 'B7QK-2M9X-H4PD-R8TN';
    const second = '3FWD-8NCH-QX2J-V6LA';
    final twins = [
      ...connectedHost(),
      {
        'type': 'list',
        'devices': [
          for (final id in [first, second])
            {'id': id, 'name': 'Unnamed device', 'lastSeen': null, 'connected': false},
        ],
      },
    ];

    testWidgets('tell two devices of one name apart in the list and when revoking', (tester) async {
      final handle = tester.ensureSemantics();
      final app = await pumpThisPc(tester, twins);
      expect(find.text(first), findsOneWidget);
      expect(find.text(second), findsOneWidget);
      // The row itself reads the ID, not only its switch.
      expect(find.bySemanticsLabel(RegExp('^(?!Ask first)[^]*$second')), findsWidgets);
      expect(find.bySemanticsLabel('Ask first for Unnamed device, $second'), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('this-pc.revoke.$second')));
      await tester.pumpAndSettle();
      final dialog = find.byType(ConfirmBox);
      expect(find.descendant(of: dialog, matching: find.text(second)), findsOneWidget);
      expect(find.descendant(of: dialog, matching: find.text(first)), findsNothing);
      expect(find.bySemanticsLabel(RegExp(second)), findsWidgets);
      await tester.tap(find.byKey(const ValueKey('confirm-ok')));
      await tester.pumpAndSettle();
      expect(app.sent, [
        {'type': 'revoke', 'id': second},
      ]);
      handle.dispose();
    });

    testWidgets('name the device that asks to pair', (tester) async {
      final handle = tester.ensureSemantics();
      await pumpThisPc(tester, [
        ...twins,
        {'type': 'pairRequest', 'id': '47Z3-3QX1-AJH6-2RKB', 'name': 'Unnamed device', 'sasDisplay': '482 913'},
      ]);
      final dialog = find.byType(PairingDialog);
      expect(
        find.descendant(of: dialog, matching: find.text('47Z3-3QX1-AJH6-2RKB')),
        findsOneWidget,
      );
      expect(find.bySemanticsLabel(RegExp('47Z3-3QX1-AJH6-2RKB')), findsWidgets);
      handle.dispose();
    });
  });

  group('This PC not connected', () {
    final cases = {
      DisconnectReason.hostNotRunning: 'BubblePlay host is not running',
      DisconnectReason.notTrusted: 'Host not trusted',
      DisconnectReason.protocol: 'Host sent something unreadable',
      DisconnectReason.io: 'Connection to the host lost',
      DisconnectReason.unsupported: 'Host version not supported',
    };
    for (final MapEntry(key: reason, value: title) in cases.entries) {
      testWidgets('${reason.name} says $title and offers no actions', (tester) async {
        final app = await pumpThisPc(tester, [
          {'type': 'disconnected', 'reason': reason.name},
        ]);
        expect(find.text(title), findsOneWidget);
        expect(find.text('Pair'), findsNothing);
        expect(find.text('Revoke'), findsNothing);
        expect(app.sent, isEmpty);
      });
    }

    testWidgets('before the first line it says it is connecting', (tester) async {
      await pumpThisPc(tester, []);
      expect(find.text('Connecting to the BubblePlay host'), findsOneWidget);
    });
  });
}
