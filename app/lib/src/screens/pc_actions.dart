import 'dart:math' as math;

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_intents.dart';
import '../model/model.dart';

/// Connects to the PC the surrounding actions are for.
class ConnectPcIntent extends Intent {
  const ConnectPcIntent();
}

/// Asks for a new name for the PC the surrounding actions are for.
class RenamePcIntent extends Intent {
  const RenamePcIntent();
}

/// Asks to forget the PC the surrounding actions are for.
class ForgetPcIntent extends Intent {
  const ForgetPcIntent();
}

/// Confirms the typed name in the rename box.
class _SubmitRenameIntent extends Intent {
  const _SubmitRenameIntent();
}

StatusPill pcStatusPill(RemotePc pc) {
  switch (pc.problem) {
    case PcProblem.relayUnreachable:
      return const StatusPill('Relay unreachable', kind: StatusKind.attention);
    case PcProblem.notAccepted:
      return const StatusPill('Not accepted', kind: StatusKind.danger);
    case PcProblem.keyChanged:
      return const StatusPill('PC key changed', kind: StatusKind.danger);
    case null:
      return pc.online
          ? const StatusPill('Online', kind: StatusKind.online)
          : const StatusPill('Offline', kind: StatusKind.offline);
  }
}

/// "Last mode Game" for a PC that has been used, "Last seen 2 Oct" otherwise, "Never connected".
String pcLastText(RemotePc pc) {
  final mode = pc.lastMode;
  if (mode != null) {
    return 'Last mode ${mode == StreamMode.game ? 'Game' : 'Work'}';
  }
  final seen = pc.lastSeen;
  return seen == null ? 'Never connected' : 'Last seen $seen';
}

String _lastSession(RemotePc pc) {
  final seen = pc.lastSeen;
  final mode = pc.lastMode;
  final parts = [
    ?seen,
    if (mode != null) mode == StreamMode.game ? 'Game mode' : 'Work mode',
  ];
  return parts.isEmpty ? 'Never' : parts.join(', ');
}

/// Details of the selected PC on desktop, with Connect, Rename and Forget.
class PcDetail extends StatelessWidget {
  const PcDetail({super.key, required this.pc});

  final RemotePc pc;

  @override
  Widget build(BuildContext context) {
    // Centred in the pane; it scrolls when large text makes it taller than the window.
    final panel = DetailPanel(
      eyebrow: 'Selected',
      title: pc.name,
      id: pc.id,
      rows: [
        KeyValueRow('Relay', pc.relay, mono: true),
        KeyValueRow('Allowed', pc.allowed),
        KeyValueRow('Last session', _lastSession(pc)),
        if (pc.problem != null) ...[
          const Gap(Space.md),
          _ProblemNotice(pc.problem!),
        ],
      ],
      actions: [
        PrimaryButton(
          label: 'Connect to ${pc.name}',
          icon: Ico.monitorPlay,
          expand: true,
          intent: ActIntent(Connect(pcId: pc.id)),
        ),
        // Forget goes under Rename when large text leaves no room beside it. Each button keeps
        // its own width rather than the run's.
        Wrap(
          alignment: WrapAlignment.spaceBetween,
          children: [
            IntrinsicWidth(
              child: const TextBtn(
                'Rename',
                icon: Ico.pencil,
                intent: RenamePcIntent(),
              ),
            ),
            IntrinsicWidth(
              child: TextBtn(
                'Forget ${pc.name}',
                icon: Ico.trash,
                intent: const ForgetPcIntent(),
              ),
            ),
          ],
        ),
      ],
    );
    return LayoutBuilder(
      builder: (context, box) => SingleChildScrollView(
        padding: const EdgeInsets.all(Space.xl),
        child: ConstrainedBox(
          constraints: BoxConstraints(
            minHeight: math.max(box.maxHeight - 2 * Space.xl, 0),
          ),
          child: Center(
            child: Actions(
              actions: {
                RenamePcIntent: IntentAction<RenamePcIntent>(
                  (intent, context) => renamePc(context, pc),
                ),
                ForgetPcIntent: IntentAction<ForgetPcIntent>(
                  (intent, context) => forgetPc(context, pc),
                ),
              },
              child: panel,
            ),
          ),
        ),
      ),
    );
  }
}

class _ProblemNotice extends StatelessWidget {
  const _ProblemNotice(this.problem);

  final PcProblem problem;

  @override
  Widget build(BuildContext context) {
    final (title, message) = switch (problem) {
      PcProblem.relayUnreachable => (
        'Relay unreachable',
        "The PC's relay did not answer, so its state is unknown.",
      ),
      PcProblem.notAccepted => (
        'This device is not accepted',
        "The PC refused the last connection: this device's key is not on its list.",
      ),
      PcProblem.keyChanged => (
        'PC key changed',
        'The PC answered with a key that does not match the one saved when it was paired.',
      ),
    };
    return NoticeBanner(
      kind: problem == PcProblem.relayUnreachable
          ? NoticeKind.attention
          : NoticeKind.danger,
      title: title,
      message: message,
    );
  }
}

/// Phone: a sheet with Connect, Rename and Forget for one PC.
Future<void> showPcActions(BuildContext context, RemotePc pc) {
  final controller = AppScope.of(context).controller;
  return showSheet<void>(
    context,
    (sheet) => Actions(
      actions: {
        ConnectPcIntent: IntentAction<ConnectPcIntent>((intent, sheet) {
          Navigator.of(sheet).pop();
          controller.act(Connect(pcId: pc.id));
        }),
        RenamePcIntent: IntentAction<RenamePcIntent>((intent, sheet) {
          Navigator.of(sheet).pop();
          renamePc(context, pc);
        }),
        ForgetPcIntent: IntentAction<ForgetPcIntent>((intent, sheet) {
          Navigator.of(sheet).pop();
          forgetPc(context, pc);
        }),
      },
      child: SheetSurface(
        children: [
          SheetHeader(pc.name),
          const SheetItem(
            label: 'Connect',
            icon: Ico.monitorPlay,
            intent: ConnectPcIntent(),
          ),
          const SheetItem(
            label: 'Rename',
            icon: Ico.pencil,
            intent: RenamePcIntent(),
          ),
          const SheetItem(
            label: 'Forget',
            icon: Ico.trash,
            danger: true,
            intent: ForgetPcIntent(),
          ),
        ],
      ),
    ),
  );
}

Future<void> forgetPc(BuildContext context, RemotePc pc) async {
  final controller = AppScope.of(context).controller;
  final yes = await showConfirm(
    context,
    title: 'Forget ${pc.name}?',
    message: 'This device will no longer be paired with it. Pair again to reconnect.',
    confirmLabel: 'Forget',
    danger: true,
  );
  if (yes) await controller.act(Forget(pcId: pc.id));
}

Future<void> renamePc(BuildContext context, RemotePc pc) async {
  final controller = AppScope.of(context).controller;
  final name = await showModalPanel<String>(
    context,
    (dialog) => _RenameBox(initial: pc.name),
    width: Widths.form,
    shrink: true,
  );
  if (name != null && name.trim().isNotEmpty && name.trim() != pc.name) {
    await controller.act(Rename(pcId: pc.id, name: name.trim()));
  }
}

class _RenameBox extends StatefulWidget {
  const _RenameBox({required this.initial});

  final String initial;

  @override
  State<_RenameBox> createState() => _RenameBoxState();
}

class _RenameBoxState extends State<_RenameBox> {
  late final TextEditingController _controller = TextEditingController(
    text: widget.initial,
  );

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Actions(
    actions: {
      _SubmitRenameIntent: IntentAction<_SubmitRenameIntent>(
        (intent, context) => Navigator.of(context).pop(_controller.text),
      ),
    },
    child: Padding(
      padding: const EdgeInsets.all(Space.xl),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            'Rename PC',
            style: ts(context.type.h3, context.colors.textPrimary),
          ),
          const Gap(Space.md),
          SettingsField(
            controller: _controller,
            autofocus: true,
            onSubmitted: (text) => Navigator.of(context).pop(text),
          ),
          const Gap(Space.lg),
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: const [
              SecondaryButton(label: 'Cancel', intent: DismissIntent()),
              Gap(Space.sm),
              PrimaryButton(label: 'Rename', intent: _SubmitRenameIntent()),
            ],
          ),
        ],
      ),
    ),
  );
}
