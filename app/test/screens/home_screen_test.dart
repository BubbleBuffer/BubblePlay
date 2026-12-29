import 'package:bb_ui/bb_ui.dart' show StatusKind;
import 'package:bubbleplay_app/src/model/model.dart';
import 'package:bubbleplay_app/src/screens/home_pcs.dart';
import 'package:bubbleplay_app/src/screens/pc_actions.dart';
import 'package:flutter/widgets.dart' show EditableText, SizedBox, TextSelection, ValueKey;
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';

const _studio = '77VH-7M56-8GJK-Y12J';

void main() {
  group('home on desktop', () {
    testWidgets('has Your PCs on the left and This PC on the right', (tester) async {
      await pumpApp(tester, contractState('home'));
      expect(find.text('Connect to another PC'), findsNothing);
      expect(find.text('Your PCs'), findsOneWidget);
      expect(find.text('Studio'), findsOneWidget);
      expect(find.text(_studio), findsNothing);
      expect(find.text('This PC'), findsOneWidget);
      expect(find.text('Not connected'), findsOneWidget);
      expect(find.text('Add'), findsOneWidget);
      expect(find.text('Settings'), findsOneWidget);
      // What the rework removed.
      expect(find.text('Pair a new PC'), findsNothing);
      expect(find.text('This device'), findsNothing);
    });

    testWidgets('Connect on the PC row sends the Connect action for that PC', (tester) async {
      final app = await pumpApp(tester, contractState('home'));
      await tester.tap(find.byKey(const ValueKey('home.pc.connect.$_studio')));
      await tester.pump();
      expect(app.actions.single, {
        'Connect': {'pc_id': _studio},
      });
    });

    testWidgets('Add a PC starts pairing', (tester) async {
      final app = await pumpApp(tester, contractState('home'));
      await tester.tap(find.byKey(const ValueKey('home.add-pc')));
      await tester.pump();
      expect(app.actions.single, 'StartPairing');
    });

    testWidgets('an empty list offers Add a PC as its one main action', (tester) async {
      final app = await pumpApp(tester, contractState('home_empty'));
      expect(find.text('No PCs yet'), findsOneWidget);
      expect(
        find.text('On the PC, open BubblePlay and choose Pair to get a code.'),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const ValueKey('home.add-pc')));
      await tester.pump();
      expect(app.actions.single, 'StartPairing');
    });

    testWidgets('the more menu holds Rename and Forget', (tester) async {
      await pumpApp(tester, contractState('home'));
      await tester.tap(find.byKey(const ValueKey('home.pc.more.$_studio')));
      await tester.pumpAndSettle();
      expect(find.text('Rename'), findsOneWidget);
      expect(find.text('Forget'), findsOneWidget);
    });

    testWidgets('Rename opens with the name selected and typing replaces it, Enter saves', (tester) async {
      final app = await pumpApp(tester, contractState('home'));
      await tester.tap(find.byKey(const ValueKey('home.pc.more.$_studio')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('home.pc.rename')));
      await tester.pumpAndSettle();
      final field = tester.widget<EditableText>(find.byType(EditableText));
      expect(field.focusNode.hasFocus, isTrue);
      expect(field.controller.selection, const TextSelection(baseOffset: 0, extentOffset: 6));
      await tester.enterText(find.byType(EditableText), 'Office');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(app.actions.single, {
        'Rename': {'pc_id': _studio, 'name': 'Office'},
      });
    });

    testWidgets('Forget asks first and then sends the action', (tester) async {
      final app = await pumpApp(tester, contractState('home'));
      await tester.tap(find.byKey(const ValueKey('home.pc.more.$_studio')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('home.pc.forget')));
      await tester.pumpAndSettle();
      expect(app.actions, isEmpty);
      expect(find.text('Forget Studio?'), findsOneWidget);
    });

    testWidgets('a PC with a problem says so on its row', (tester) async {
      await pumpApp(tester, contractState('home_problems'));
      expect(find.text('Not reachable'), findsOneWidget);
      expect(find.text('Did not answer the last time.'), findsOneWidget);
    });

    testWidgets('a PC that needs pairing offers that, and Connect in its menu', (tester) async {
      const laptop = '55EE-66FF-77GG-88HH';
      final app = await pumpApp(tester, contractState('home_problems'));
      expect(find.text('Connect'), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('home.pc.more.$laptop')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('home.pc.connect')));
      await tester.pumpAndSettle();
      expect(app.actions.single, {
        'Connect': {'pc_id': laptop},
      });
      await tester.tap(find.byKey(const ValueKey('home.pc.pair.$laptop')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('confirm-ok')));
      await tester.pumpAndSettle();
      expect(app.actions.skip(1), [
        {
          'Forget': {'pc_id': laptop},
        },
        'StartPairing',
      ]);
    });

    testWidgets('each side has one accent action', (tester) async {
      // The left side: Connect on the last used PC, the other Connect buttons are secondary.
      await pumpApp(tester, contractState('home_problems'));
      expect(
        find.descendant(of: find.byType(ConnectPane), matching: findAccentButtons),
        findsOneWidget,
      );
    });
  });

  group('last used PC', () {
    RemotePc pc(String id, {String? seen}) => RemotePc(
      id: id,
      name: id,
      kind: PcKind.desktop,
      relay: 'r',
      online: true,
      allowed: 'yes',
      lastSeen: seen,
    );

    test('is the one connected last, else the first ever connected, else the first', () {
      final never = pc('A');
      final seen = pc('B', seen: 'Today');
      expect(lastUsedPc([], connectedId: 'A'), isNull);
      expect(lastUsedPc([never, seen], connectedId: 'A'), never);
      expect(lastUsedPc([never, seen]), seen);
      expect(lastUsedPc([never]), never);
    });
  });

  group('PC row state', () {
    test('shows each problem and use time in the pill and line', () {
      RemotePc pc({
        bool online = false,
        PcProblem? problem,
        StreamMode? mode,
        String? seen,
      }) => RemotePc(
        id: 'PC',
        name: 'PC',
        kind: PcKind.desktop,
        relay: 'r',
        online: online,
        lastMode: mode,
        lastSeen: seen,
        allowed: 'View and input',
        problem: problem,
      );
      final cases = <(String, RemotePc, String?, StatusKind?, String)>[
        (
          'relay unreachable',
          pc(problem: PcProblem.relayUnreachable),
          'Not reachable',
          StatusKind.attention,
          'Did not answer the last time.',
        ),
        (
          'not accepted',
          pc(problem: PcProblem.notAccepted),
          'Not accepted',
          StatusKind.danger,
          'The PC no longer accepts this device.',
        ),
        (
          'key changed',
          pc(problem: PcProblem.keyChanged),
          'PC key changed',
          StatusKind.danger,
          'The PC answers with a different key. If it was reinstalled, pair again.',
        ),
        ('never connected', pc(), null, null, 'Never connected'),
        (
          'used today',
          pc(online: true, mode: StreamMode.work, seen: 'Today 09:12'),
          'Online',
          StatusKind.online,
          'Last used today 09:12',
        ),
        (
          'yesterday',
          pc(mode: StreamMode.work, seen: 'Yesterday 18:40'),
          null,
          null,
          'Last used yesterday 18:40',
        ),
        (
          'game mode',
          pc(mode: StreamMode.game, seen: '2 Oct'),
          null,
          null,
          'Last used 2 Oct · Game mode',
        ),
        (
          'game mode without a time',
          pc(mode: StreamMode.game),
          null,
          null,
          'Used before · Game mode',
        ),
      ];
      for (final (name, item, label, kind, line) in cases) {
        final pill = pcStatusPill(item);
        expect(pill?.label, label, reason: '$name pill');
        expect(pill?.kind, kind, reason: '$name kind');
        expect(pcMetaText(item), line, reason: '$name line');
      }
    });
  });

  group('home on a phone', () {
    Future<TestApp> pumpPhone(WidgetTester tester, [String state = 'home']) =>
        pumpApp(tester, contractState(state), screen: Screen.phone, windows: false);

    testWidgets('has no This PC section on Android', (tester) async {
      await pumpPhone(tester);
      expect(find.text('This PC'), findsNothing);
      expect(find.text('Your PCs'), findsOneWidget);
      expect(find.text('Add'), findsOneWidget);
    });

    testWidgets('tapping a PC row connects to it', (tester) async {
      final app = await pumpPhone(tester);
      expect(find.text('Connect'), findsNothing);
      await tester.tap(find.byKey(const ValueKey('home.pc.connect.$_studio')));
      await tester.pump();
      expect(app.actions.single, {
        'Connect': {'pc_id': _studio},
      });
    });

    testWidgets('the actions button opens the menu without connecting', (tester) async {
      final app = await pumpPhone(tester);
      await tester.tap(find.bySemanticsLabel('Actions for Studio'));
      await tester.pumpAndSettle();
      expect(find.text('Rename'), findsOneWidget);
      expect(find.text('Forget'), findsOneWidget);
      expect(app.actions, isEmpty);
    });

    testWidgets('a PC that needs pairing pairs from its row', (tester) async {
      const laptop = '55EE-66FF-77GG-88HH';
      final app = await pumpPhone(tester, 'home_problems');
      await tester.tap(find.byKey(const ValueKey('home.pc.pair.$laptop')));
      await tester.pumpAndSettle();
      expect(app.actions, isEmpty);
      await tester.tap(find.byKey(const ValueKey('confirm-ok')));
      await tester.pumpAndSettle();
      expect(app.actions, [
        {
          'Forget': {'pc_id': laptop},
        },
        'StartPairing',
      ]);
    });

    testWidgets('the gear opens Settings, with PCs and without', (tester) async {
      for (final state in ['home', 'home_empty']) {
        await tester.pumpWidget(const SizedBox.shrink());
        await pumpPhone(tester, state);
        await tester.tap(find.byKey(const ValueKey('home.settings')));
        await tester.pumpAndSettle();
        expect(find.text('Settings'), findsOneWidget, reason: state);
      }
    });

    testWidgets('a narrow Windows window stacks This PC under the list', (tester) async {
      await pumpApp(tester, contractState('home'), screen: Screen.phone, windows: true);
      await tester.scrollUntilVisible(find.text('This PC'), 200);
      expect(find.text('This PC'), findsOneWidget);
    });
  });
}
