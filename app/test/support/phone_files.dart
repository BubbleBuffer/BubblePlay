import 'package:bb_ui/bb_ui.dart' show EdgeStrip, EdgeTab;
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

Future<void> _fromStrip(WidgetTester tester, String label) async {
  await tester.tap(find.byType(EdgeTab));
  await tester.pumpAndSettle();
  final button = find.descendant(of: find.byType(EdgeStrip), matching: find.text(label));
  await tester.ensureVisible(button);
  await tester.pumpAndSettle();
  await tester.tap(button);
  await tester.pumpAndSettle();
}

/// Opens the Files panel from the strip.
Future<void> openFilesPanel(WidgetTester tester) => _fromStrip(tester, 'Files');

/// Opens the session's Settings from the strip.
Future<void> openPhoneSettings(WidgetTester tester) => _fromStrip(tester, 'Settings');
