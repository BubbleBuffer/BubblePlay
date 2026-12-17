import 'package:bubbleplay_app/src/model/model.dart';
import 'package:bubbleplay_app/src/session/diagnostics.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';

void main() {
  test('the stats panel has an Encryption row with the value the app reports, and none when unknown', () {
    String? row(String encryption) {
      final state = contractState('session', (state) {
        ((state['session']! as Map)['stats']! as Map)['encryption'] = encryption;
      })! as Map;
      final metrics = sessionMetrics(Session.fromJson(state['session']), zoom: 1);
      final found = metrics.where((metric) => metric.label == 'Encryption');
      return found.isEmpty ? null : found.single.value;
    }

    expect(row('End to end'), 'End to end');
    expect(row('Relay can read'), 'Relay can read');
    expect(row(''), isNull);
  });
}
