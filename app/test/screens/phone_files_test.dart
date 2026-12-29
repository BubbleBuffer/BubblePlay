import 'package:bb_ui/bb_ui.dart' show Button, SheetSurface, Toggle;
import 'package:bubbleplay_app/src/session/session_files.dart';
import 'package:flutter/widgets.dart' show ValueKey;
import 'package:flutter_test/flutter_test.dart';

import '../support/harness.dart';
import '../support/phone_files.dart';

void main() {
  Future<(TestApp, FakeSessionFiles)> open(WidgetTester tester, {bool offer = true}) async {
    final files = FakeSessionFiles();
    final app = await pumpApp(
      tester,
      phoneFilesState(offer: offer),
      screen: Screen.phone,
      windows: false,
      phoneFiles: files,
    );
    return (app, files);
  }

  testWidgets('an offer shows over the picture and nothing is fetched before Download', (tester) async {
    final (app, _) = await open(tester);
    expect(find.text('2 files from PC · 3.0 MB'), findsOneWidget);
    expect(app.actions, isEmpty);
    await tester.tap(find.text('Download'));
    await tester.pumpAndSettle();
    expect(app.actions, [
      {'Files': 'Download'},
    ]);
    expect(find.text('Downloading\u2026'), findsOneWidget);
    expect(find.text('Send files'), findsNothing, reason: 'the offer starts the download in place');
  });

  testWidgets('the sheet spans the phone, picks with it, cancels, and opens and shares a download', (tester) async {
    final (app, files) = await open(tester, offer: false);
    await openFilesPanel(tester);
    expect(tester.getSize(find.byType(SheetSurface)).width, Screen.phone.width);
    expect(find.text('1.0 MB of 4.0 MB · sending to PC · 3 more waiting'), findsOneWidget);
    expect(find.text('This phone could not read the file.'), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('files-send')));
    await tester.tap(find.text('Open'));
    await tester.tap(find.text('Share'));
    await tester.tap(find.text('Cancel'));
    await tester.pump();
    expect(files.calls, ['pick', 'open 3', 'share 3']);
    expect(app.actions, [
      {
        'Files': {
          'Cancel': {'id': 1},
        },
      },
    ]);
  });

  testWidgets('a notice shows for a moment, the newest alone, and a download can be opened from it', (tester) async {
    final (_, files) = await open(tester, offer: false);
    files.say(const FileNotice(FileNoticeKind.failedUp, name: 'a.txt', error: 'connection'));
    await tester.pump();
    expect(find.text("Couldn't send a.txt"), findsOneWidget);
    expect(find.text('The connection dropped; the transfer was stopped.'), findsOneWidget);
    files.say(const FileNotice(FileNoticeKind.downloaded, name: 'plan.pdf', id: 3));
    await tester.pump();
    expect(find.text("Couldn't send a.txt"), findsNothing);
    expect(find.text('Saved plan.pdf to Downloads'), findsOneWidget);
    await tester.tap(find.widgetWithText(Button, 'Open'));
    await tester.pumpAndSettle();
    expect(files.calls, ['open 3']);
    expect(find.text('Saved plan.pdf to Downloads'), findsNothing);
  });

  testWidgets('the phone has the switch for copying from the PC automatically', (tester) async {
    final (app, _) = await open(tester, offer: false);
    await openPhoneSettings(tester);
    final toggle = find.byWidgetPredicate((w) => w is Toggle && w.semanticLabel == 'Copy from the PC automatically');
    await tester.ensureVisible(toggle);
    await tester.tap(toggle);
    await tester.pump();
    expect(app.actions, [
      {'SetAutoCopy': false},
    ]);
  });
}
