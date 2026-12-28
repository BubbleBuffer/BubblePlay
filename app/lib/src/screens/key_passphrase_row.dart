import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/services.dart' show TextInputAction;
import 'package:flutter/widgets.dart';

import '../key_passphrase.dart';

/// Opens the passphrase of this device's key.
class EditKeyPassphraseIntent extends Intent {
  const EditKeyPassphraseIntent();
}

/// "Passphrase" of this device's key, with Set or Change.
class KeyPassphraseRow extends StatefulWidget {
  const KeyPassphraseRow({super.key, required this.passphrase});

  final KeyPassphrase passphrase;

  @override
  State<KeyPassphraseRow> createState() => _KeyPassphraseRowState();
}

class _KeyPassphraseRowState extends State<KeyPassphraseRow> {
  /// Null until the platform has said it, or when the key cannot be read.
  bool? _isSet;

  @override
  void initState() {
    super.initState();
    unawaited(_read());
  }

  Future<void> _read() async {
    bool? isSet;
    try {
      isSet = await widget.passphrase.isSet();
    } catch (_) {
      isSet = null;
    }
    if (mounted) setState(() => _isSet = isSet);
  }

  Future<void> _edit(bool isSet) async {
    final done = await showModalPanel<String>(
      context,
      (panel) => _PassphraseForm(passphrase: widget.passphrase, isSet: isSet),
      width: Widths.form,
      shrink: true,
    );
    if (done == null || !mounted) return;
    unawaited(_read());
    showToast(context, builder: (context, progress) => ToastCard(title: done));
  }

  @override
  Widget build(BuildContext context) {
    final isSet = _isSet;
    return Actions(
      actions: {
        EditKeyPassphraseIntent: IntentAction<EditKeyPassphraseIntent>(
          (intent, _) => unawaited(_edit(isSet!)),
          enabled: (intent) => isSet != null,
        ),
      },
      child: SettingsRow(
        label: 'Passphrase',
        // Not const: the button must rebuild as the answer enables its Action.
        trailing: Button.secondary(
          key: const ValueKey('key-passphrase'),
          label: isSet ?? false ? 'Change' : 'Set',
          semanticLabel: isSet ?? false ? 'Change passphrase' : 'Set passphrase',
          intent: const EditKeyPassphraseIntent(),
        ),
      ),
    );
  }
}

class _SaveIntent extends Intent {
  const _SaveIntent();
}

class _RemoveIntent extends Intent {
  const _RemoveIntent();
}

/// Asks for the passphrases and changes it; pops what was done. What is typed lives only here.
class _PassphraseForm extends StatefulWidget {
  const _PassphraseForm({required this.passphrase, required this.isSet});

  final KeyPassphrase passphrase;
  final bool isSet;

  @override
  State<_PassphraseForm> createState() => _PassphraseFormState();
}

class _PassphraseFormState extends State<_PassphraseForm> {
  final _current = TextEditingController();
  final _next = TextEditingController();
  final _repeat = TextEditingController();
  bool _busy = false;
  bool _differ = false;
  String? _failed;

  bool get _opens => !_busy && (!widget.isSet || _current.text.isNotEmpty);
  bool get _complete => _opens && _next.text.isNotEmpty && _repeat.text.isNotEmpty;

  @override
  void dispose() {
    _current.dispose();
    _next.dispose();
    _repeat.dispose();
    super.dispose();
  }

  void _save() {
    if (!_complete) return;
    if (_next.text != _repeat.text) return setState(() => _differ = true);
    unawaited(_change(_next.text, widget.isSet ? 'Passphrase changed' : 'Passphrase set'));
  }

  Future<void> _change(String? next, String done) async {
    setState(() {
      _busy = true;
      _differ = false;
      _failed = null;
    });
    String? failed;
    try {
      failed = await widget.passphrase.change(current: widget.isSet ? _current.text : null, next: next);
    } catch (_) {
      failed = 'The passphrase could not be changed.';
    }
    if (!mounted) return;
    if (failed == null) return Navigator.of(context).pop(done);
    setState(() {
      _busy = false;
      _failed = failed;
    });
  }

  Widget _field(TextEditingController text, String label, {bool first = false, String? error, bool last = false}) => Padding(
        padding: const EdgeInsets.only(bottom: Space.md),
        child: Field(
          controller: text,
          label: label,
          autofocus: first,
          obscured: true,
          error: error,
          textInputAction: last ? TextInputAction.done : TextInputAction.next,
          onSubmitted: last ? (_) => _save() : null,
        ),
      );

  @override
  Widget build(BuildContext context) => Actions(
        actions: {
          _SaveIntent: IntentAction<_SaveIntent>((intent, _) => _save(), enabled: (intent) => _complete),
          _RemoveIntent: IntentAction<_RemoveIntent>(
            (intent, _) => unawaited(_change(null, 'Passphrase removed')),
            enabled: (intent) => _opens,
          ),
        },
        // Scrolls by itself: a phone on its side has less room than the form.
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(Space.xl),
          child: ListenableBuilder(
            listenable: Listenable.merge([_current, _next, _repeat]),
            builder: (context, _) => Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text(
                  widget.isSet ? 'Change passphrase' : 'Set passphrase',
                  style: ts(context.type.h3, context.colors.textPrimary),
                ),
                const Gap(Space.md),
                if (widget.isSet) _field(_current, 'Current passphrase', first: true, error: _failed),
                _field(_next, 'New passphrase', first: !widget.isSet, error: widget.isSet ? null : _failed),
                _field(
                  _repeat,
                  'Repeat the passphrase',
                  last: true,
                  error: _differ ? 'The two passphrases do not match.' : null,
                ),
                const Gap(Space.sm),
                // Not const: the buttons must rebuild as the typed text enables their Actions.
                Button.primary(label: 'Save', intent: const _SaveIntent()),
                if (widget.isSet) ...[
                  const Gap(Space.sm),
                  Button.secondary(
                    label: 'Remove',
                    semanticLabel: 'Remove passphrase',
                    intent: const _RemoveIntent(),
                  ),
                ],
                const Gap(Space.sm),
                const Button.secondary(label: 'Cancel', intent: DismissIntent()),
              ],
            ),
          ),
        ),
      );
}
