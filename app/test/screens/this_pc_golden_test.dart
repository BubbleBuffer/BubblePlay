@Tags(['golden'])
library;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/devices_fixtures.dart';
import '../support/harness.dart';

/// One golden per state, dark and light, at desktop width, and the states with device IDs or notices
/// also in a Windows window as narrow as a phone (This PC is Windows only). Files land in
/// `goldens/this_pc_<state>_<size>_<theme>.png`, written on the CI platform (Linux), never on a
/// developer PC.
void main() {
  final scenes = <String, List<Map<String, Object?>>>{
    'idle': connectedHost(),
    'relay_offline': connectedHost(relayOnline: false),
    'pairing': [...connectedHost(), pairWaitingMsg()],
    'request': [...connectedHost(), pairWaitingMsg(), pairRequestMsg()],
    'done': [
      ...connectedHost(),
      {'type': 'pairDone', 'id': '47Z3-3QX1-AJH6-2RKB', 'name': 'Galaxy Tab'},
    ],
    'denied': [
      ...connectedHost(),
      {'type': 'pairDenied'},
    ],
    'save_error': [
      ...connectedHost(),
      {'type': 'saveError', 'message': 'The trusted list could not be written.'},
    ],
    'no_host': [
      {'type': 'disconnected', 'reason': 'hostNotRunning'},
    ],
    'not_trusted': [
      {'type': 'disconnected', 'reason': 'notTrusted'},
    ],
    'retrying': [
      {'type': 'disconnected', 'reason': 'io'},
    ],
  };
  const narrow = {'idle', 'relay_offline', 'request', 'save_error'};
  void golden(
    String name,
    Screen screen,
    List<Map<String, Object?>> messages, [
    Future<void> Function(WidgetTester tester)? setUp,
  ]) {
    for (final brightness in Brightness.values) {
      final file = 'this_pc_${name}_${screen.name}_${brightness.name}';
      testWidgets('golden $file', (tester) async {
        await pumpThisPc(
          tester,
          messages,
          brightness: brightness,
          size: Size(screen.width, screen.height),
        );
        await setUp?.call(tester);
        await expectLater(find.byType(WidgetsApp), matchesGoldenFile('goldens/$file.png'));
      });
    }
  }

  for (final MapEntry(key: name, value: messages) in scenes.entries) {
    golden(name, Screen.desktop, messages);
    if (narrow.contains(name)) golden(name, Screen.phone, messages);
  }
  for (final screen in Screen.values) {
    // The list after the "Paired" dialog is closed, and the revoke confirmation over the list.
    golden('new_device', screen, newlyPaired(), (tester) async {
      await tester.tap(find.text('Done'));
      await tester.pumpAndSettle();
      // The new device is the last row.
      await tester.ensureVisible(find.text('Revoke').last);
      await tester.pumpAndSettle();
    });
    golden('revoke', screen, connectedHost(), (tester) async {
      await tester.ensureVisible(find.text('Revoke').first);
      await tester.tap(find.text('Revoke').first);
      await tester.pumpAndSettle();
    });
  }
}
