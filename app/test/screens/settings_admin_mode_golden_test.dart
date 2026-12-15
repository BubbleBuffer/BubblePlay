@Tags(['golden'])
library;

import 'package:bubbleplay_app/src/update/update_channel.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_update_channel.dart';
import '../support/harness.dart';

/// The Admin mode switch in Settings, off, on and after a request that could not be carried out, light and dark.
/// Files land in `goldens/settings_admin_<state>_desktop_<theme>.png`, written on the CI platform.
void main() {
  const states = {
    'off': UpdateState(phase: UpdatePhase.idle, adminMode: false),
    'on': UpdateState(phase: UpdatePhase.idle, adminMode: true),
    'failed': UpdateState(phase: UpdatePhase.idle, adminMode: false, adminFailed: true),
  };
  for (final MapEntry(key: name, value: state) in states.entries) {
    for (final brightness in Brightness.values) {
      final golden = 'settings_admin_${name}_desktop_${brightness.name}';
      testWidgets('golden $golden', (tester) async {
        final updates = FakeUpdateChannel(state);
        addTearDown(updates.dispose);
        await pumpApp(
          tester,
          contractState('home'),
          updates: updates,
          brightness: brightness,
          size: const Size(1000, 1100),
        );
        await tester.tap(find.text('Settings'));
        await tester.pumpAndSettle();
        await expectLater(find.byType(WidgetsApp), matchesGoldenFile('goldens/$golden.png'));
      });
    }
  }
}
