@Tags(['golden'])
library;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';

/// Opens Settings from the PC list.
Future<void> openSettings(WidgetTester tester) async {
  await tester.tap(find.byKey(const ValueKey('home.settings')));
  await tester.pumpAndSettle();
}

void main() {
  goldenScenes('settings', {
    'panel': Scene(contractState('home'), setUp: openSettings),
    'passphrase': Scene(
      contractState('home'),
      setUp: (tester) async {
        await openSettings(tester);
        await tester.tap(find.byKey(const ValueKey('key-passphrase')));
        await tester.pumpAndSettle();
        await tester.enterText(find.byType(EditableText).at(1), 'one');
        await tester.enterText(find.byType(EditableText).at(2), 'two');
        await tester.pump();
        await tester.enterText(find.byType(EditableText).first, 'test');
        await tester.pump();
        await tester.tap(find.text('Save'));
        await tester.pumpAndSettle();
      },
      passphrase: FakeKeyPassphrase('test'),
      sizes: const [Screen.phone],
    ),
    'phone': Scene(
      contractState('home'),
      setUp: (tester) async {
        await openSettings(tester);
        await tester.drag(find.byType(ListView).last, const Offset(0, -260));
        await tester.pumpAndSettle();
      },
      sizes: const [Screen.phone],
    ),
    'exported': Scene(contractState('home'), setUp: (tester) async {
      await openSettings(tester);
      await tester.tap(find.text('Export'));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(EditableText), 'pw');
      await tester.pump();
      await tester.tap(find.text('Export').last);
      await tester.pump();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
    }),
  });
}
