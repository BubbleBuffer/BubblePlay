@Tags(['golden'])
library;

import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';
import 'incoming_link_test.dart' show testLink;

void main() {
  goldenScenes('pairing', {
    'pair_enter': contractState('pair_enter'),
    'pair_link': Scene(
      contractState('pair_enter'),
      links: () => FakeIncomingLinks(testLink),
      setUp: (tester) => tester.pumpAndSettle(),
      sizes: const [Screen.phone],
    ),
    'pair_waiting': contractState('pair_waiting'),
    'pair_approved_pc': contractState('pair_approved_pc'),
    'pair_approved_device': contractState('pair_approved_device'),
    'pair_denied': contractState('pair_denied'),
    'pair_timed_out': contractState('pair_timed_out'),
    'approval_waiting': contractState('approval'),
    'approval_denied': contractState('approval_denied'),
    'approval_timed_out': contractState('approval_timed_out'),
  });
}
