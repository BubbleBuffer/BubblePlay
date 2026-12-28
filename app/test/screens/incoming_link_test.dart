import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/app_controller.dart';
import 'package:bubbleplay_app/src/pairing/incoming_link.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';

/// A link as the platform hands it over.
const testLink = IncomingLink(PairDraft(pcId: 'K7QX-9M2P-D4WH-6R3T', code: '70Q1K-9MXR1', relay: 'other.example'));

/// A pairing link from another app is input from outside: it fills the form and does nothing else.
void main() {
  testWidgets('a link opens Add a PC filled in, and only the person pairs', (tester) async {
    final links = FakeIncomingLinks();
    final app = await pumpApp(tester, contractState('home'), size: const Size(360, 480), windows: false, links: links);
    links.open(testLink);
    await tester.pumpAndSettle();
    expect(app.actions, ['StartPairing']);
    app.channel.push(contractState('pair_enter'));
    await app.controller.refresh();
    await tester.pumpAndSettle();
    expect(find.text('Link read'), findsOneWidget);
    expect(find.text('K7QX-9M2P-D4WH-6R3T'), findsOneWidget);
    expect(find.text('other.example'), findsOneWidget);
    expect(app.actions, ['StartPairing'], reason: 'nothing is sent before Pair is pressed');
    expect(app.controller.incomingLink.value, isNull);

    await tester.ensureVisible(find.byKey(const ValueKey('pair.submit')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('pair.submit')));
    await tester.pump();
    expect(app.actions.last, {
      'SubmitPairing': {
        'link': null,
        'pc_id': 'K7QX-9M2P-D4WH-6R3T',
        'code': '70Q1K-9MXR1',
        'relay': 'https://other.example',
      },
    });
  });

  testWidgets('a link that started the app waits until the key is unlocked', (tester) async {
    final app = await pumpApp(tester, contractState('enroll_unlock'), windows: false, links: FakeIncomingLinks(testLink));
    await tester.pumpAndSettle();
    expect(app.actions, isEmpty);
    app.channel.push(contractState('home'));
    await app.controller.refresh();
    await tester.pumpAndSettle();
    expect(app.actions, ['StartPairing']);
  });

  for (final (state, link, said) in [
    ('session', testLink, 'Leave the session to open a pairing link'),
    ('pair_waiting', testLink, 'Another connection is waiting. The pairing link was not opened'),
    ('home', const IncomingLink(null), 'That link is not a valid pairing link'),
  ]) {
    testWidgets('a link on $state is refused with a message and changes nothing', (tester) async {
      final links = FakeIncomingLinks();
      final app = await pumpApp(tester, contractState(state), windows: false, links: links);
      links.open(link);
      await tester.pump();
      await tester.pump();
      expect(find.widgetWithText(ToastCard, said), findsOneWidget);
      expect(app.actions, isEmpty);
      expect(app.controller.incomingLink.value, isNull);
      await tester.pump(const Duration(seconds: 20));
      await tester.pump(const Duration(seconds: 1));
    });
  }
}
