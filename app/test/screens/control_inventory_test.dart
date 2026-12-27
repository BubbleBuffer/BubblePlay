import 'package:bb_ui/bb_ui.dart';
import 'package:bb_ui_testing/bb_ui_testing.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/devices_fixtures.dart';
import '../support/harness.dart';

/// The main views each show one control per action: no action on two controls, no look-alike
/// controls for different actions (see bb-ui docs/testing.md, "Control inventory"). A deliberate
/// repeat goes in control-allowlist.txt with its reason.
void main() {
  const allowlist = 'test/control-allowlist.txt';

  Future<void> check(
    WidgetTester tester,
    String view,
    String state, {
    Screen screen = Screen.desktop,
    Future<void> Function(WidgetTester tester)? setUp,
  }) async {
    await pumpApp(
      tester,
      contractState(state),
      screen: screen,
      windows: screen == Screen.desktop,
    );
    await setUp?.call(tester);
    expectDistinctControls(
      takeControlInventory(tester, view: view),
      allowlist: allowlist,
    );
  }

  group('control inventory', () {
    testWidgets(
      'PC list, desktop',
      (tester) => check(tester, 'home-desktop', 'home'),
    );

    testWidgets(
      'PC list, phone',
      (tester) => check(tester, 'home-phone', 'home', screen: Screen.phone),
    );

    testWidgets(
      'PC list, no PCs yet',
      (tester) => check(tester, 'home-empty', 'home_empty'),
    );

    testWidgets(
      'first run',
      (tester) => check(tester, 'enroll-first-run', 'first_run'),
    );

    testWidgets(
      'key created',
      (tester) => check(tester, 'enroll-created', 'enroll_created'),
    );

    testWidgets(
      'key unlock',
      (tester) => check(tester, 'enroll-unlock', 'enroll_unlock'),
    );

    testWidgets(
      'pair enter',
      (tester) => check(tester, 'pair-enter', 'pair_enter'),
    );

    testWidgets(
      'pair waiting',
      (tester) => check(tester, 'pair-waiting', 'pair_waiting'),
    );

    testWidgets('session strip', (tester) async {
      await check(
        tester,
        'session-strip',
        'session',
        setUp: (tester) async {
          await tester.tap(find.byType(EdgeTab));
          await tester.pumpAndSettle();
        },
      );
    });

    testWidgets('session keys, phone', (tester) async {
      await check(
        tester,
        'session-keys',
        'session_placeholder',
        screen: Screen.phone,
        setUp: (tester) async {
          await tester.tap(find.byKey(const ValueKey('session-keyboard')));
          await tester.pumpAndSettle();
        },
      );
    });

    testWidgets('session settings', (tester) async {
      await check(
        tester,
        'session-settings',
        'session',
        setUp: (tester) async {
          await tester.tap(find.byType(EdgeTab));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Settings'));
          await tester.pumpAndSettle();
        },
      );
    });

    testWidgets('settings panel', (tester) async {
      await check(
        tester,
        'settings',
        'home',
        setUp: (tester) async {
          await tester.tap(find.text('Settings'));
          await tester.pumpAndSettle();
        },
      );
    });

    testWidgets('This PC with the pairing dialog', (tester) async {
      await pumpThisPc(tester, [...connectedHost(), pairWaitingMsg()]);
      expectDistinctControls(
        takeControlInventory(tester, view: 'this-pc-pairing'),
        allowlist: allowlist,
      );
    });

    testWidgets('This PC with a pairing request', (tester) async {
      await pumpThisPc(tester, [
        ...connectedHost(),
        pairWaitingMsg(),
        pairRequestMsg(),
      ]);
      expectDistinctControls(
        takeControlInventory(tester, view: 'this-pc'),
        allowlist: allowlist,
      );
    });
  });
}
