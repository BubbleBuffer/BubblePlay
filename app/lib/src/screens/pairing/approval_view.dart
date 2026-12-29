import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../../app_intents.dart';
import '../../model/model.dart';

/// A PC that asks its owner before it lets this device in: the wait, and how it ended. Only the
/// three outcomes the core raises for it get a panel here; anything else is not shown.
class ApprovalView extends StatelessWidget {
  const ApprovalView({super.key, required this.approval, required this.pcName});

  final Approval approval;
  final String pcName;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        KeyValueRow('PC', pcName),
        const Gap(Space.xxs),
        KeyValueRow('PC ID', approval.pcId, mono: true),
        const Gap(Space.lg),
        switch (approval.outcome) {
          Denied() => _ended(
            context,
            kind: NoticeKind.danger,
            message: 'Denied at the PC.',
          ),
          TimedOut() => _ended(
            context,
            kind: NoticeKind.attention,
            message: 'Nobody at the PC answered.',
          ),
          _ => _waiting(context),
        },
      ],
    );
  }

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
                'Allow this device on the PC to continue.',
                style: ts(context.type.ui, c.textPrimary),
              ),
            ),
            Text(
              '${approval.waitingSecs} s',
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

  Widget _ended(
    BuildContext context, {
    required NoticeKind kind,
    required String message,
  }) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    mainAxisSize: MainAxisSize.min,
    children: [
      NoticeBanner(kind: kind, message: message),
      const Gap(Space.xl),
      const Button.primary(
        label: 'Retry',
        expand: true,
        intent: ActIntent(Retry()),
      ),
      if (!context.sizeClass.isCompact) ...[
        const Gap(Space.sm),
        const Button.secondary(
          label: 'Back',
          semanticLabel: 'Back to PCs',
          intent: ActIntent(CancelFlow()),
        ),
      ],
    ],
  );
}
