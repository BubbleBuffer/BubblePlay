import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../logging/app_log.dart';

/// Asks to delete this device's key.
class RemoveKeyIntent extends Intent {
  const RemoveKeyIntent();
}

/// "Remove" for this device's key, behind a confirm. It also works for a key that cannot be opened or whose
/// passphrase is lost: without it the app could not be used again. Only a phone offers it.
class RemoveKeyButton extends StatelessWidget {
  const RemoveKeyButton({super.key});

  Future<void> _remove(BuildContext context) async {
    final key = AppScope.of(context).passphrase;
    final yes = await showConfirm(
      context,
      title: "Remove this device's key?",
      message: 'Without an exported copy it cannot be recovered.',
      confirmLabel: 'Remove',
      danger: true,
    );
    if (!yes || key == null || !context.mounted) return;
    final navigator = Navigator.of(context);
    try {
      await key.remove();
      navigator.popUntil((route) => route.isFirst); // the setup waits under the settings
    } catch (e) {
      AppLog.error('RemoveKey', 'The key could not be removed', error: e);
      if (!context.mounted) return;
      showToast(context, builder: (context, progress) => const ToastCard(title: 'The key could not be removed'));
    }
  }

  @override
  Widget build(BuildContext context) => Actions(
        actions: {
          RemoveKeyIntent: IntentAction<RemoveKeyIntent>((intent, context) => unawaited(_remove(context))),
        },
        child: const Button.danger(
          key: ValueKey('key-remove'),
          label: 'Remove',
          semanticLabel: 'Remove key',
          intent: RemoveKeyIntent(),
        ),
      );
}
