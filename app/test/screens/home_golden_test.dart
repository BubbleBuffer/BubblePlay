@Tags(['golden'])
library;

import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';

void main() {
  goldenScenes('home', {
    'list': contractState('home'),
    'empty': contractState('home_empty'),
    'problems': contractState('home_problems'),
    // Three PCs: online (last used, so the one accent), offline, and relay unreachable.
    'three': contractState('home', (state) {
      final pcs = state['pcs'] as List;
      final first = pcs.first as Map;
      pcs.add({
        ...first,
        'id': '11AA-22BB-33CC-44DD',
        'name': 'Laptop',
        'kind': 'Laptop',
        'online': false,
        'last_mode': 'Work',
        'last_seen': 'Yesterday 18:40',
      });
      pcs.add({
        ...first,
        'id': '55EE-66FF-77GG-88HH',
        'name': 'Office',
        'online': false,
        'problem': 'RelayUnreachable',
      });
    }),
  });
}
