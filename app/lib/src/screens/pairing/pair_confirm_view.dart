import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../../app_intents.dart';
import '../../model/model.dart';

/// The pairing wait: the number to compare with the PC, and how the request ended.
class PairConfirmView extends StatelessWidget {
  const PairConfirmView({super.key, required this.confirm});

  final PairConfirm confirm;

  @override
  Widget build(BuildContext context) {
    final waiting = confirm.outcome is Waiting;
    // No number has arrived yet: the connection to the relay is still being made.
    final connecting = waiting && confirm.number == 0;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        KeyValueRow('PC', confirm.pcName),
        const Gap(Space.xxs),
        KeyValueRow('PC ID', confirm.pcId, mono: true),
        const Gap(Space.lg),
        if (waiting && !connecting) ...[
          ComparisonNumber(
            confirm.number.toString().padLeft(6, '0'),
            group: 3,
            label: 'Number',
          ),
          const Gap(Space.lg),
        ],
        _outcome(context),
      ],
    );
  }

  Widget _outcome(BuildContext context) => switch (confirm.outcome) {
    Waiting() => _waiting(context),
    final Approved approved => _paired(approved.by),
    final Denied denied => _ended(
      context,
      kind: NoticeKind.danger,
      title: 'Pairing denied',
      message: 'Denied ${_who(denied.by)}.',
    ),
    TimedOut() => _ended(
      context,
      kind: NoticeKind.attention,
      title: 'Pairing timed out',
      message: 'Nobody answered.',
    ),
    Cancelled() => _ended(
      context,
      kind: NoticeKind.attention,
      title: 'Pairing closed',
      message: 'The pairing window on the PC was closed.',
    ),
  };

  String _who(Answerer by) => switch (by) {
    Pc() => 'at the PC',
    Device(:final name) => 'by $name',
  };

  Widget _waiting(BuildContext context) {
    final c = context.colors;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Row(
          children: [
            const Spinner(),
            const Gap(Space.md),
            Expanded(
              child: Text(
                confirm.number == 0
                    ? 'Connecting…'
                    : 'If the PC shows the same number, approve it there.',
                style: ts(context.type.ui, c.textPrimary),
              ),
            ),
            Text(
              '${confirm.waitingSecs} s',
              style: ts(context.type.uiSmall, c.textSecondary),
            ),
          ],
        ),
        if (!context.sizeClass.isCompact) ...[
          const Gap(Space.xl),
          const Button.secondary(
            label: 'Cancel',
            intent: ActIntent(CancelFlow()),
          ),
        ],
      ],
    );
  }

  Widget _paired(Answerer by) => _banner(
    kind: NoticeKind.success,
    title: 'Paired',
    message: 'Approved ${_who(by)}.',
    actions: const [
      Button.primary(
        label: 'Done',
        expand: true,
        intent: ActIntent(CancelFlow()),
      ),
    ],
  );

  Widget _ended(
    BuildContext context, {
    required NoticeKind kind,
    required String title,
    required String message,
  }) => _banner(
    kind: kind,
    title: title,
    message: message,
    actions: [
      const Button.primary(
        label: 'Pair again',
        expand: true,
        intent: ActIntent(StartPairing()),
      ),
      if (!context.sizeClass.isCompact) ...[
        const Gap(Space.sm),
        const Button.secondary(
          label: 'Close',
          intent: ActIntent(CancelFlow()),
        ),
      ],
    ],
  );

  Widget _banner({
    required NoticeKind kind,
    required String title,
    required String message,
    required List<Widget> actions,
  }) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    mainAxisSize: MainAxisSize.min,
    children: [
      NoticeBanner(kind: kind, title: title, message: message),
      const Gap(Space.xl),
      ...actions,
    ],
  );
}
