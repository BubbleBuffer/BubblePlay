import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

/// A session on a phone, as `SessionFiles.kt` tells it: an upload with three files behind it, a
/// finished download, a failed upload and, with [offer], two files the PC offers.
Object? phoneFilesState({bool offer = true}) => contractState('session', (state) {
      (state['session']! as Map<String, Object?>)
        ..['link'] = 'Live'
        ..['secure'] = null
        ..['notice'] = null
        ..['captured'] = false
        ..['crop'] = null
        ..['files'] = {
          'capable': true,
          'available': true,
          'status': null,
          'offer': offer ? {'count': 2, 'bytes': 3 << 20} : null,
          'rows': [
            _row(1, 'Up', 'holiday.mp4', 'Active', bytes: 1 << 20, size: 4 << 20)..['queued'] = 3,
            _row(3, 'Down', 'plan.pdf', 'Done'),
            _row(4, 'Up', 'notes.txt', 'Failed', error: 'unreadable'),
          ],
          'drag': null,
          'drop_progress': null,
        };
    });

Map<String, Object?> _row(int id, String direction, String name, String state,
        {int bytes = 0, int size = 0, String? error}) =>
    {
      'id': id,
      'direction': direction,
      'name': name,
      'purpose': 'Save',
      'size': size,
      'bytes': bytes,
      'state': state,
      'error': error,
    };

/// Opens the Files panel from the menu of the key bar.
Future<void> openFilesPanel(WidgetTester tester) => tapControl(tester, 'files');

/// Opens the session's Settings from the menu of the key bar.
Future<void> openPhoneSettings(WidgetTester tester) => tapControl(tester, 'settings');
