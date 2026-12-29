import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import 'echo.dart';
import 'session_intents.dart';
import 'session_keys.dart';

/// The Shortcuts menu: chords the person cannot type on the remote PC, in the web viewer's order or,
/// on a phone, those of the platform ([SessionKeys.shortcuts]). Picking one sends it and closes the menu.
Future<void> openShortcuts(BuildContext context) async {
  final echo = EchoScope.of(context);
  final keys = AppScope.of(context).keys;
  final chords = keys == null
      ? [
          for (final shortcut in Shortcut.values)
            KeyShortcut(shortcut.label, shortcut.chord.split('+')),
        ]
      : await keys.shortcuts();
  if (!context.mounted) return;
  await showPickerSheet<void>(
    context,
    title: 'Shortcuts',
    (panel) => Actions(
      actions: {
        SendChordIntent: IntentAction<SendChordIntent>((intent, context) {
          Navigator.of(context).pop();
          if (keys != null) unawaited(sendShortcut(keys, intent.index, chords[intent.index].keys.join('+'), echo));
        }),
      },
      child: _ShortcutsMenu(
        chords: chords,
        intent: (index) =>
            keys == null ? SendShortcutIntent(Shortcut.values[index]) : SendChordIntent(index),
      ),
    ),
    desktopWidth: AppSizes.settingsWidth,
  );
}

/// Sends one of a phone's shortcuts and says so with its keys.
Future<void> sendShortcut(SessionKeys keys, int index, String chord, Echo? echo) async {
  try {
    await keys.shortcut(index);
    echo?.say('$chord sent');
  } catch (_) {
    echo?.say('Shortcut not sent');
  }
}

class _ShortcutsMenu extends StatelessWidget {
  const _ShortcutsMenu({required this.chords, required this.intent});

  final List<KeyShortcut> chords;
  final Intent Function(int index) intent;

  @override
  Widget build(BuildContext context) => Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final (index, chord) in chords.indexed)
            MenuItem(
              key: ValueKey('shortcut-$index'),
              label: chord.label,
              trailing: KeyChord(chord.keys),
              intent: intent(index),
            ),
        ],
      );
}
