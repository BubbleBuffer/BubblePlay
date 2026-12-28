import 'dart:convert';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import 'enroll_screen.dart' show exportedKeyFileName;

/// Exports the device key to a file the person picks (see [exportKeyFile]).
class ExportKeyIntent extends Intent {
  const ExportKeyIntent();
}

/// Asks how the key file is protected, then saves it where the person picks. The file is sealed
/// under a passphrase typed here; leaving it unprotected takes a second, explicit confirm. A key
/// that has a passphrase already leaves under that one.
/// Returns whether a file was written. Errors propagate to the caller.
Future<bool> exportKeyFile(BuildContext context) async {
  final env = AppScope.of(context);
  String? passphrase;
  if (env.controller.sealsKeyExport && !(await env.passphrase?.isSet() ?? false)) {
    if (!context.mounted) return false;
    final choice = await showModalPanel<String>(
      context,
      (panel) => const _PassphraseBox(),
      width: Widths.form,
      shrink: true,
    );
    if (choice == null || !context.mounted) return false;
    if (choice.isEmpty) {
      final plain = await showConfirm(
        context,
        title: 'Export without passphrase?',
        message: 'Anyone with this file can use this device key.',
        confirmLabel: 'Export',
        danger: true,
      );
      if (!plain || !context.mounted) return false;
    } else {
      passphrase = choice;
    }
  }
  final text = await env.controller.exportKey(passphrase: passphrase);
  if (!context.mounted) return false;
  return await env.files.save(exportedKeyFileName, utf8.encode(text)) != null;
}

/// Exports with the typed passphrase.
class _ConfirmPassphraseIntent extends Intent {
  const _ConfirmPassphraseIntent();
}

/// Exports without a passphrase.
class _SkipPassphraseIntent extends Intent {
  const _SkipPassphraseIntent();
}

/// Pops the passphrase, or an empty string for "no passphrase"; cancel pops null.
class _PassphraseBox extends StatefulWidget {
  const _PassphraseBox();

  @override
  State<_PassphraseBox> createState() => _PassphraseBoxState();
}

class _PassphraseBoxState extends State<_PassphraseBox> {
  final TextEditingController _passphrase = TextEditingController();

  @override
  void dispose() {
    _passphrase.dispose();
    super.dispose();
  }

  void _submit() {
    if (_passphrase.text.isNotEmpty) {
      Navigator.of(context).pop(_passphrase.text);
    }
  }

  @override
  Widget build(BuildContext context) => Actions(
    actions: {
      _ConfirmPassphraseIntent: IntentAction<_ConfirmPassphraseIntent>(
        (intent, context) => _submit(),
        enabled: (intent) => _passphrase.text.isNotEmpty,
      ),
      _SkipPassphraseIntent: IntentAction<_SkipPassphraseIntent>(
        (intent, context) => Navigator.of(context).pop(''),
      ),
    },
    child: Padding(
      padding: const EdgeInsets.all(Space.xl),
      child: ListenableBuilder(
        listenable: _passphrase,
        builder: (context, _) => Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              'Key file passphrase',
              style: ts(context.type.h3, context.colors.textPrimary),
            ),
            const Gap(Space.md),
            Field(
              controller: _passphrase,
              autofocus: true,
              obscured: true,
              placeholder: 'Passphrase',
              onSubmitted: (_) => _submit(),
            ),
            const Gap(Space.lg),
            // Not const: the button must rebuild as the typed text enables its Action.
            Button.primary(
              label: 'Export',
              intent: const _ConfirmPassphraseIntent(),
            ),
            const Gap(Space.sm),
            const Button.secondary(
              label: 'Skip',
              semanticLabel: 'Skip the passphrase',
              intent: _SkipPassphraseIntent(),
            ),
            const Gap(Space.sm),
            const Button.secondary(label: 'Cancel', intent: DismissIntent()),
          ],
        ),
      ),
    ),
  );
}
