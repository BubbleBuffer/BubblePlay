import 'package:bubbleplay_app/src/update/update_channel.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_update_channel.dart';
import '../support/harness.dart';

void main() {
  test('the tray report is read defensively', () {
    expect(
      UpdateState.parse({'status': 'ready', 'available': '0.2.0', 'autoCheck': false}),
      const UpdateState(phase: UpdatePhase.ready, available: '0.2.0', autoCheck: false),
    );
    for (final bad in <Object?>[null, 'ready', 42, <String, Object?>{}, {'status': 'install'}, {'status': 3}]) {
      expect(UpdateState.parse(bad).phase, UpdatePhase.unavailable, reason: '$bad');
      expect(UpdateState.parse(bad).offered, isFalse);
    }
    expect(UpdateState.parse({'status': 'idle', 'available': 5, 'autoCheck': 'yes'}).available, isNull);
    expect(UpdateState.parse({'status': 'idle', 'autoCheck': 'yes'}).autoCheck, isTrue);
  });

  testWidgets('Update ready sits beside Settings only while an update is offered, and asks the tray once per press', (
    tester,
  ) async {
    final updates = FakeUpdateChannel(const UpdateState(phase: UpdatePhase.idle));
    addTearDown(updates.dispose);
    await pumpApp(tester, contractState('home'), updates: updates);
    expect(find.text('Update ready'), findsNothing);
    expect(find.text('Settings'), findsOneWidget);

    updates.value = const UpdateState(phase: UpdatePhase.ready, available: '0.2.0');
    await tester.pump();
    expect(find.text('Update ready'), findsOneWidget);
    await tester.tap(find.text('Update ready'));
    await tester.pump();
    expect(updates.applied, 1);

    updates.value = const UpdateState(phase: UpdatePhase.error);
    await tester.pump();
    expect(find.text('Update ready'), findsNothing);
  });

  testWidgets('the Settings switch asks the tray to turn the check on or off', (tester) async {
    final updates = FakeUpdateChannel(const UpdateState(phase: UpdatePhase.idle));
    addTearDown(updates.dispose);
    await pumpApp(tester, contractState('home'), updates: updates);
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    expect(find.text('Check for updates automatically'), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('settings.autoUpdate')));
    await tester.pump();
    expect(updates.autoCheckAsks, [false]);
  });

  testWidgets('without a tray report there is no update control anywhere', (tester) async {
    final updates = FakeUpdateChannel();
    addTearDown(updates.dispose);
    await pumpApp(tester, contractState('home'), updates: updates);
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    expect(find.text('Check for updates automatically'), findsNothing);
    expect(find.text('Update ready'), findsNothing);
  });
}
