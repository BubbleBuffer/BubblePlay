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

/// Your PCs, each with a way to connect and a more menu, and Add a PC. This is the only pane
/// Android has.
class ConnectPane extends StatelessWidget {
  const ConnectPane({
    super.key,
    required this.pcs,
    required this.lastUsed,
    required this.compact,
    this.settings,
  });

  final List<RemotePc> pcs;

  /// The PC whose Connect is the pane's accent action.
  final RemotePc? lastUsed;
  final bool compact;

  /// The phone's way into Settings, in the title row; null where the screen has a footer.
  final Widget? settings;

  @override
  Widget build(BuildContext context) {
    // Beside the title; at large text it goes under it.
    final largeText = MediaQuery.textScalerOf(context).scale(1) > 1.3;
    final last = lastUsed;
    final accentId = last == null || pcNeedsPairing(last) ? null : last.id;
    final settings = this.settings;
    final addPc = IntrinsicWidth(
      child: Button.secondary(
        key: const ValueKey('home.add-pc'),
        label: 'Add',
        semanticLabel: 'Add a PC',
        icon: Ico.plus,
        intent: const ActIntent(StartPairing()),
      ),
    );
    final besideTitle = largeText || pcs.isEmpty ? null : addPc;
    return Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      SectionHeader(
        'Your PCs',
        trailing: settings == null
            ? besideTitle
            : Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  settings,
                  if (besideTitle != null) ...[const Gap(Space.sm), besideTitle],
                ],
              ),
      ),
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
        for (final (index, pc) in pcs.indexed) ...[
          if (compact && index > 0) const Gap(Space.sm),
          PcRow(
            key: ValueKey(pc.id),
            pc: pc,
            accent: pc.id == accentId,
            compact: compact,
          ),
        ],
    ],
  );
  }
}

/// One of Your PCs. Wide: a Connect button (accent on the last used PC; Pair again when that is
/// the next step) and the more menu.
/// Narrow: the row itself connects, or pairs again when that is the next step, and the last used
/// PC's row is accented; the more menu is its only button.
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
    final pairKey = ValueKey('home.pc.pair.${pc.id}');
    final pairing = pcNeedsPairing(pc);
    final kindIcon = pc.kind == PcKind.laptop ? Ico.laptop : Ico.monitor;
    if (compact) {
      return DeviceRow(
        key: pairing ? pairKey : connectKey,
        framed: true,
        accent: accent,
        icon: accent ? Ico.monitorPlay : kindIcon,
        title: pc.name,
        status: pcStatusPill(pc),
        meta: [pcMetaText(pc)],
        semanticLabel: pairing ? 'Pair ${pc.name} again' : 'Connect to ${pc.name}',
        intent: pairing ? PairPcAgainIntent(pc.id) : connect,
        trailing: more,
      );
    }
    final connectButton = pairing
        ? Button.secondary(
            key: pairKey,
            label: 'Pair again',
            size: ControlSize.md,
            intent: PairPcAgainIntent(pc.id),
          )
        : accent
        ? Button.primary(
            key: connectKey,
            label: 'Connect',
            size: ControlSize.md,
            icon: Ico.monitorPlay,
            intent: connect,
          )
        : Button.secondary(
            key: connectKey,
            label: 'Connect',
            size: ControlSize.md,
            intent: connect,
          );
    return DeviceRow(
      icon: kindIcon,
      title: pc.name,
      status: pcStatusPill(pc),
      meta: [pcMetaText(pc)],
      trailing: Row(
        mainAxisSize: MainAxisSize.min,
        children: [connectButton, const Gap(Space.xs), more],
      ),
    );
  }
}
