import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app_intents.dart';
import '../model/model.dart';
import 'pc_actions.dart';

/// Opens a PC's more menu (Rename, Forget) from its row: a popover beside the button, a sheet on
/// a phone-sized window.
class ShowPcActionsIntent extends ValueIntent {
  const ShowPcActionsIntent(this.pcId);

  final String pcId;

  @override
  List<Object?> get props => [pcId];
}

/// The PC the main screen offers to connect to first: the one this app last connected to, else
/// the first one that has been connected to before, else the first. Null when there are none.
RemotePc? lastUsedPc(List<RemotePc> pcs, {String? connectedId}) {
  if (pcs.isEmpty) return null;
  for (final pc in pcs) {
    if (pc.id == connectedId) return pc;
  }
  for (final pc in pcs) {
    if (pc.lastMode != null || pc.lastSeen != null) return pc;
  }
  return pcs.first;
}

/// Your PCs, each with Connect and a more menu, and Add a PC. This is the only pane Android has.
class ConnectPane extends StatelessWidget {
  const ConnectPane({
    super.key,
    required this.pcs,
    required this.lastUsed,
    required this.compact,
  });

  final List<RemotePc> pcs;

  /// The PC whose Connect is the pane's accent action.
  final RemotePc? lastUsed;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    // Beside the title; at large text it goes under it.
    final largeText = MediaQuery.textScalerOf(context).scale(1) > 1.3;
    final last = lastUsed;
    final accentId = last == null || pcNeedsPairing(last) ? null : last.id;
    final addPc = IntrinsicWidth(
      child: Button.secondary(
        key: const ValueKey('home.add-pc'),
        label: 'Add',
        semanticLabel: 'Add a PC',
        icon: Ico.plus,
        intent: const ActIntent(StartPairing()),
      ),
    );
    return Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      SectionHeader('Your PCs', trailing: largeText || pcs.isEmpty ? null : addPc),
      if (largeText && pcs.isNotEmpty) ...[const Gap(Space.sm), addPc],
      const Gap(Space.md),
      if (pcs.isEmpty)
        EmptyState(
          icon: Ico.monitor,
          title: 'No PCs yet',
          message: 'On the PC, open BubblePlay and choose Pair to get a code.',
          action: const Button.primary(
            key: ValueKey('home.add-pc'),
            label: 'Add',
            semanticLabel: 'Add a PC',
            icon: Ico.plus,
            intent: ActIntent(StartPairing()),
          ),
        )
      else
        for (final pc in pcs)
          PcRow(
            key: ValueKey(pc.id),
            pc: pc,
            accent: pc.id == accentId,
            compact: compact,
          ),
    ],
  );
  }
}

/// One of Your PCs. Wide: a Connect button (accent on the last used PC; Pair again when that is
/// the next step) and the more menu.
/// Narrow: the Connect button sits under the row, full width, and the more menu is the row's
/// only button.
class PcRow extends StatelessWidget {
  const PcRow({
    super.key,
    required this.pc,
    required this.accent,
    required this.compact,
  });

  final RemotePc pc;
  final bool accent;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final connect = ActIntent(Connect(pcId: pc.id));
    final more = Button.icon(
      Ico.more,
      key: ValueKey('home.pc.more.${pc.id}'),
      size: ControlSize.xl,
      semanticLabel: 'Actions for ${pc.name}',
      intent: ShowPcActionsIntent(pc.id),
    );
    final connectKey = ValueKey('home.pc.connect.${pc.id}');
    final connectButton = pcNeedsPairing(pc)
        ? Button.secondary(
            key: ValueKey('home.pc.pair.${pc.id}'),
            label: 'Pair again',
            size: compact ? null : ControlSize.md,
            expand: compact,
            intent: PairPcAgainIntent(pc.id),
          )
        : accent
        ? Button.primary(
            key: connectKey,
            label: 'Connect',
            size: compact ? null : ControlSize.md,
            icon: Ico.monitorPlay,
            expand: compact,
            intent: connect,
          )
        : Button.secondary(
            key: connectKey,
            label: 'Connect',
            size: compact ? null : ControlSize.md,
            expand: compact,
            intent: connect,
          );
    final row = DeviceRow(
      icon: pc.kind == PcKind.laptop ? Ico.laptop : Ico.monitor,
      title: pc.name,
      status: pcStatusPill(pc),
      meta: [pcMetaText(pc)],
      trailing: compact
          ? more
          : Row(
              mainAxisSize: MainAxisSize.min,
              children: [connectButton, const Gap(Space.xs), more],
            ),
    );
    if (!compact) return row;
    // Narrow: Connect is a labelled button under the row, as wide as the row.
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        row,
        Padding(
          padding: const EdgeInsets.only(bottom: Space.md),
          child: connectButton,
        ),
      ],
    );
  }
}
