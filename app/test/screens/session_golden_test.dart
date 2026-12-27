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

/// Opens the keyboard and holds Ctrl for the next key.
Future<void> openKeyboard(WidgetTester tester) async {
  await tester.tap(find.byKey(const ValueKey('session-keyboard')));
  await tester.pumpAndSettle();
  await tester.tap(find.text('Ctrl'));
  await tester.pumpAndSettle();
}

/// The pad of keys, with Shift locked.
Future<void> openKeysPad(WidgetTester tester) async {
  await tester.tap(find.byKey(const ValueKey('session-keys')));
  await tester.pumpAndSettle();
  await tester.longPress(find.text('Shift'));
  await tester.pumpAndSettle();
}

/// The session with a PC that takes input.
void _connected(Map<String, Object?> state) => (state['session'] as Map)
  ..['link'] = 'Live'
  ..['secure'] = null
  ..['notice'] = null;

void main() {
  goldenScenes('session', {
    'closed': contractState('session'),
    'strip': Scene(contractState('session'), setUp: openStrip),
    'stats': Scene(contractState('session'), setUp: openStats),
    'settings': Scene(contractState('session'), setUp: openSettings),
    'typing': Scene(contractState('session', _connected), setUp: openKeyboard, sizes: const [Screen.phone]),
    'keys': Scene(contractState('session', _connected), setUp: openKeysPad, sizes: const [Screen.phone]),
    'placeholder': Scene(contractState('session_placeholder'), setUp: openStrip),
  });
}
