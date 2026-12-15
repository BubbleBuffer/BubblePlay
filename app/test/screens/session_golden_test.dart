@Tags(['golden'])
library;

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';

/// Taps the tab so the strip is open in the picture.
Future<void> openStrip(WidgetTester tester) async {
  await tester.tap(find.byType(EdgeTab));
  await tester.pumpAndSettle();
}

/// Opens Settings from the open strip.
Future<void> openSettings(WidgetTester tester) async {
  await openStrip(tester);
  final settings = find.descendant(of: find.byType(EdgeStrip), matching: find.text('Settings'));
  // The strip scrolls when its controls do not fit the width, so bring Settings into view first.
  await tester.ensureVisible(settings);
  await tester.pumpAndSettle();
  await tester.tap(settings);
  await tester.pumpAndSettle();
}

/// Shows the stream metrics through Settings, Diagnostics.
Future<void> openStats(WidgetTester tester) async {
  await openSettings(tester);
  await tester.tap(find.text('Show'));
  await tester.pumpAndSettle();
  Navigator.of(tester.element(find.text('Stream metrics'))).pop();
  await tester.pumpAndSettle();
}

void main() {
  goldenScenes('session', {
    'closed': contractState('session'),
    'strip': Scene(contractState('session'), setUp: openStrip),
    'stats': Scene(contractState('session'), setUp: openStats),
    'settings': Scene(contractState('session'), setUp: openSettings),
    'placeholder': Scene(contractState('session_placeholder'), setUp: openStrip),
  });
}
