import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/model/model.dart';
import 'package:bubbleplay_app/src/screens/home_pcs.dart';
import 'package:flutter/widgets.dart' show EditableText, TextSelection, ValueKey;
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';

const _studio = '77VH-7M56-8GJK-Y12J';

void main() {
  group('home on desktop', () {
    testWidgets('has Connect to another PC on the left and This PC on the right', (tester) async {
      await pumpApp(tester, contractState('home'));
      expect(find.text('Connect to another PC'), findsOneWidget);
      expect(find.text('Your PCs'), findsOneWidget);
      expect(find.text('Studio'), findsOneWidget);
      expect(find.text('This PC'), findsOneWidget);
      expect(find.text('Not connected'), findsOneWidget);
      expect(find.text('Add a PC'), findsOneWidget);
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
      expect(find.text('Relay unreachable'), findsOneWidget);
    });

    testWidgets('each side has one accent action', (tester) async {
      // The left side: Connect on the last used PC, the other Connect buttons are secondary.
      await pumpApp(tester, contractState('home_problems'));
      expect(
        find.descendant(of: find.byType(ConnectPane), matching: find.byType(PrimaryButton)),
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

  group('home on a phone', () {
    testWidgets('has no This PC section on Android', (tester) async {
      await pumpApp(tester, contractState('home'), screen: Screen.phone, windows: false);
      expect(find.text('This PC'), findsNothing);
      expect(find.text('Your PCs'), findsOneWidget);
      expect(find.text('Add a PC'), findsOneWidget);
    });

    testWidgets('each row has a labelled Connect button', (tester) async {
      final app = await pumpApp(tester, contractState('home'), screen: Screen.phone, windows: false);
      expect(find.text('Connect'), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('home.pc.connect.$_studio')));
      await tester.pump();
      expect(app.actions.single, {
        'Connect': {'pc_id': _studio},
      });
    });

    testWidgets('the actions button opens Rename and Forget', (tester) async {
      await pumpApp(tester, contractState('home'), screen: Screen.phone, windows: false);
      await tester.tap(find.bySemanticsLabel('Actions for Studio'));
      await tester.pumpAndSettle();
      expect(find.text('Rename'), findsOneWidget);
      expect(find.text('Forget'), findsOneWidget);
    });

    testWidgets('a narrow Windows window stacks This PC under the list', (tester) async {
      await pumpApp(tester, contractState('home'), screen: Screen.phone, windows: true);
      await tester.scrollUntilVisible(find.text('This PC'), 200);
      expect(find.text('This PC'), findsOneWidget);
    });
  });
}
