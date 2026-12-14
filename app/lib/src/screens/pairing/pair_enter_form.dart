import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../../app.dart';
import '../../app_intents.dart';
import '../../model/model.dart';

const _pcIdGroups = [4, 4, 4, 4];
const _codeGroups = [5, 5];

/// Sends the pairing request typed into the form.
class _SubmitPairingIntent extends Intent {
  const _SubmitPairingIntent();
}

/// The pairing input: the PC ID and one-time code from the tray, or a remote request that
/// needs no code.
class PairEnterForm extends StatefulWidget {
  const PairEnterForm({super.key, required this.remote, this.error});

  final bool remote;
  final String? error;

  @override
  State<PairEnterForm> createState() => _PairEnterFormState();
}

class _PairEnterFormState extends State<PairEnterForm> {
  final _link = TextEditingController();
  final _pcId = TextEditingController();
  final _code = TextEditingController();
  final _relay = TextEditingController();

  @override
  void dispose() {
    _link.dispose();
    _pcId.dispose();
    _code.dispose();
    _relay.dispose();
    super.dispose();
  }

  void _submit() {
    final controller = AppScope.of(context).controller;
    final pcId = formatCode(_pcId.text, _pcIdGroups);
    final relay = _relay.text.trim();
    if (widget.remote) {
      controller.act(RequestRemotePairing(pcId: pcId, relay: relay));
      return;
    }
    final link = _link.text.trim();
    controller.act(
      SubmitPairing(
        link: link.isEmpty ? null : link,
        pcId: pcId,
        code: formatCode(_code.text, _codeGroups),
        relay: relay,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final c = context.colors;
    final error = widget.error;
    final withCode = !widget.remote;
    return Actions(
      actions: {
        _SubmitPairingIntent: IntentAction<_SubmitPairingIntent>(
          (intent, context) => _submit(),
        ),
      },
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            withCode
                ? 'On the PC, open Pair device in the tray. It shows the PC ID, a one-time code '
                      'and a link.'
                : 'Ask a PC that allows remote pairing. A device that is already paired can '
                      'approve it.',
            style: ts(context.type.ui, c.textSecondary, weight: Weight.regular),
          ),
          const Gap(Space.xl),
          if (withCode) ...[
            const SectionLabel('Pairing link (optional)'),
            const Gap(Space.xs),
            SettingsField(
              controller: _link,
              mono: true,
              placeholder: 'https://relay.example/pair#...',
            ),
            const Gap(Space.lg),
          ],
          const SectionLabel('PC ID'),
          const Gap(Space.xs),
          CodeField(
            controller: _pcId,
            groups: _pcIdGroups,
            placeholder: 'XXXX-XXXX-XXXX-XXXX',
            semanticLabel: 'PC ID',
          ),
          if (withCode) ...[
            const Gap(Space.lg),
            const SectionLabel('One-time code'),
            const Gap(Space.xs),
            CodeField(
              controller: _code,
              groups: _codeGroups,
              placeholder: 'XXXXX-XXXXX',
              semanticLabel: 'One-time code',
            ),
          ],
          const Gap(Space.lg),
          const SectionLabel('Relay'),
          const Gap(Space.xs),
          SettingsField(
            controller: _relay,
            mono: true,
            placeholder: 'https://relay.example',
            onSubmitted: (_) => _submit(),
          ),
          if (error != null) ...[
            const Gap(Space.lg),
            NoticeBanner(
              kind: NoticeKind.danger,
              title: 'Pairing did not start',
              message: error,
            ),
          ],
          const Gap(Space.xl),
          Row(
            children: [
              Expanded(
                child: PrimaryButton(
                  label: withCode ? 'Pair' : 'Send request',
                  intent: const _SubmitPairingIntent(),
                ),
              ),
              const Gap(Space.sm),
              const SecondaryButton(
                label: 'Cancel',
                intent: ActIntent(CancelFlow()),
              ),
            ],
          ),
          const Gap(Space.sm),
          Align(
            alignment: Alignment.centerLeft,
            child: TextBtn(
              withCode ? 'Pair without a code' : 'Use a code instead',
              intent: ActIntent(
                withCode ? const StartRemotePairing() : const StartPairing(),
              ),
            ),
          ),
        ],
      ),
    );
  }
}
