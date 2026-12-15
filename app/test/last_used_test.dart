import 'dart:io';

import 'package:bb_ui/bb_ui.dart';
import 'package:bubbleplay_app/src/app_controller.dart';
import 'package:bubbleplay_app/src/backend/fake_channel.dart';
import 'package:bubbleplay_app/src/last_used_store.dart';
import 'package:bubbleplay_app/src/model/model.dart' as model;
import 'package:flutter/widgets.dart' show EditableText, ValueKey;
import 'package:flutter_test/flutter_test.dart';

import 'support/harness.dart';

const _first = '77VH-7M56-8GJK-Y12J';
const _second = '11AA-22BB-33CC-44DD';

/// The list [state] with a second PC on another relay added.
void _addSecond(Map<String, Object?> state) {
  final pcs = state['pcs']! as List;
  pcs.add({
    ...(pcs.first as Map),
    'id': _second,
    'name': 'Laptop',
    'kind': 'Laptop',
    'relay': 'https://second.example',
    'last_mode': null,
    'last_seen': null,
  });
}

/// Waits (on the real clock) until the saved id is [expected]; the write is not awaited by the
/// controller, so a fixed delay would make the test depend on the machine's speed.
Future<void> _saved(LastUsedStore store, String? expected) async {
  for (var i = 0; i < 100 && store.read() != expected; i++) {
    await Future<void>.delayed(const Duration(milliseconds: 50));
  }
}

void main() {
  late Directory dir;
  late LastUsedStore store;

  setUp(() {
    dir = Directory.systemTemp.createTempSync('bp-last-used-test');
    store = LastUsedStore.inDirectory(dir);
  });
  tearDown(() => dir.deleteSync(recursive: true));

  testWidgets('after a restart the accent and the relay are on the PC last connected to', (tester) async {
    // First run: a session to the second PC is live.
    final live = AppController(
      FakeChannel(
        contractState('session', (state) {
          _addSecond(state);
          final session = state['session']! as Map<String, Object?>;
          session['pc_id'] = _second;
          session['link'] = 'Live';
        }),
      ),
      waitTick: null,
      lastUsed: store,
    );
    // Real file IO needs the real clock, not the test's fake one.
    await tester.runAsync(() async {
      await live.refresh();
      await _saved(store, _second);
    });
    live.dispose();

    // Restart: a new controller over the same folder, the list and then Add a PC.
    await pumpApp(tester, contractState('pair_enter', _addSecond), lastUsed: store);
    final accent = find.byWidgetPredicate(
      (w) => w is PrimaryButton && w.key == const ValueKey('home.pc.connect.$_second'),
    );
    expect(accent, findsOneWidget);
    expect(find.byKey(const ValueKey('home.pc.connect.$_first')), findsOneWidget);
    final relay = find.descendant(
      of: find.byKey(const ValueKey('pair.relay')),
      matching: find.byType(EditableText),
    );
    expect(tester.widget<EditableText>(relay).controller.text, 'second.example');
  });

  test('a try that fails is not remembered, and a forgotten PC is dropped', () async {
    final channel = FakeChannel(contractState('home', _addSecond));
    final controller = AppController(channel, waitTick: null, lastUsed: store);
    addTearDown(controller.dispose);
    await controller.refresh();
    await controller.act(const model.Connect(pcId: _second));
    expect(store.read(), isNull);

    // A live session remembers it ...
    channel.push(
      contractState('session', (state) {
        _addSecond(state);
        final session = state['session']! as Map<String, Object?>;
        session['pc_id'] = _second;
        session['link'] = 'Live';
      }),
    );
    await _saved(store, _second);
    expect(store.read(), _second);

    // ... and the PC leaving the list forgets it.
    channel.push(contractState('home'));
    await _saved(store, null);
    expect(store.read(), isNull);
  });
}
