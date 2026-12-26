import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app_tokens.dart';
import '../model/model.dart';
import 'session_intents.dart';

/// The Shortcuts menu: chords the person cannot type on the remote PC, in the web viewer's order.
/// Picking one sends it and closes the menu.
Future<void> openShortcuts(BuildContext context) => showModalPanel<void>(
      context,
      (panel) => const _ShortcutsMenu(),
      width: AppSizes.settingsWidth,
      shrink: true,
    );

class _ShortcutsMenu extends StatelessWidget {
  const _ShortcutsMenu();

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.all(Space.xl),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  'Shortcuts',
                  style: ts(context.type.h3, context.colors.textPrimary),
                ),
              ),
              const Button.icon(
                Ico.close,
                semanticLabel: 'Close shortcuts',
                intent: DismissIntent(),
              ),
            ],
          ),
          const Gap(Space.md),
          for (final shortcut in Shortcut.values)
            MenuItem(
              key: ValueKey('shortcut-${shortcut.name}'),
              label: shortcut.label,
              trailing: Text(
                shortcut.chord,
                style: ts(context.type.uiSmall, context.colors.textSecondary),
              ),
              intent: SendShortcutIntent(shortcut),
            ),
        ],
      ),
    );
  }
}
