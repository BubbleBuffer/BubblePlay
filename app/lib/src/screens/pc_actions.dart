import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../model/model.dart';
import 'focus_field.dart';

/// Asks for a new name for the PC the surrounding actions are for.
class RenamePcIntent extends Intent {
  const RenamePcIntent();
}

/// Shows what is stored about the PC the surrounding actions are for.
class ShowPcDetailsIntent extends Intent {
  const ShowPcDetailsIntent();
}

/// Asks to forget the PC the surrounding actions are for.
class ForgetPcIntent extends Intent {
  const ForgetPcIntent();
}

/// Asks to forget [pcId] here and then opens the pairing form.
class PairPcAgainIntent extends ValueIntent {
  const PairPcAgainIntent(this.pcId);

  final String pcId;

  @override
  List<Object?> get props => [pcId];
}

/// Connects to the PC the surrounding menu is for, although its row offers to pair again.
class _ConnectPcIntent extends Intent {
  const _ConnectPcIntent();
}

/// Confirms the typed name in the rename box.
class _SubmitRenameIntent extends Intent {
  const _SubmitRenameIntent();
}

/// Whether pairing again, not connecting, is the next step for [pc].
bool pcNeedsPairing(RemotePc pc) =>
    pc.problem == PcProblem.notAccepted || pc.problem == PcProblem.keyChanged;

/// The pill for [pc]: its problem, "Online" while the relay says it is online, or none.
StatusPill? pcStatusPill(RemotePc pc) {
  switch (pc.problem) {
    case PcProblem.relayUnreachable:
      return const StatusPill('Not reachable', kind: StatusKind.attention);
    case PcProblem.notAccepted:
      return const StatusPill('Not accepted', kind: StatusKind.danger);
    case PcProblem.keyChanged:
      return const StatusPill('PC key changed', kind: StatusKind.danger);
    case null:
      return pc.online
          ? const StatusPill('Online', kind: StatusKind.online)
          : null;
  }
}

/// The row's line for [pc]: what is wrong with it, else when it was last used.
String pcMetaText(RemotePc pc) {
  switch (pc.problem) {
    case PcProblem.relayUnreachable:
      return 'Did not answer the last time.';
    case PcProblem.notAccepted:
      return 'The PC no longer accepts this device.';
    case PcProblem.keyChanged:
      return 'The PC answers with a different key. If it was reinstalled, pair again.';
    case null:
      return pcLastText(pc);
  }
}

/// "Never connected", "Last used today 09:12" or "Last used 2 Oct"; with Game as the last mode
/// it ends " · Game mode", and without a time it says "Used before".
String pcLastText(RemotePc pc) {
  final mode = pc.lastMode;
  final seen = pc.lastSeen;
  final String line;
  if (seen != null) {
    line = 'Last used ${_lowerLeadingDay(seen)}';
  } else if (mode != null) {
    line = 'Used before';
  } else {
    return 'Never connected';
  }
  return mode == StreamMode.game ? '$line · Game mode' : line;
}

String _lowerLeadingDay(String seen) {
  if (seen.startsWith('Today')) return 'today${seen.substring(5)}';
  if (seen.startsWith('Yesterday')) return 'yesterday${seen.substring(9)}';
  return seen;
}

/// Closes the popover or sheet around [surface] and runs [next] once it is gone and has given its
/// focus back, so a dialog opened by [next] keeps the focus its own autofocus takes.
Future<void> _closeThen(BuildContext surface, Future<void> Function() next) async {
  final route = ModalRoute.of(surface);
  Navigator.of(surface).pop();
  await route?.completed;
  await WidgetsBinding.instance.endOfFrame;
  await next();
}

void _connectFrom(BuildContext surface, BuildContext opener, RemotePc pc) {
  Navigator.of(surface).pop();
  unawaited(AppScope.of(opener).controller.act(Connect(pcId: pc.id)));
}

/// Desktop: a popover under the more button with Rename, Details and Forget, and Connect when the
/// row offers to pair again.
Future<void> showPcMenu(BuildContext context, RemotePc pc) {
  final opener = context;
  return showPopover<void>(
    context,
    globalRectOf(context),
    (menu) => Actions(
      actions: {
        _ConnectPcIntent: IntentAction<_ConnectPcIntent>(
          (intent, menu) => _connectFrom(menu, opener, pc),
        ),
        RenamePcIntent: IntentAction<RenamePcIntent>((intent, menu) {
          unawaited(_closeThen(menu, () async { if (opener.mounted) await renamePc(opener, pc); }));
        }),
        ShowPcDetailsIntent: IntentAction<ShowPcDetailsIntent>((intent, menu) {
          unawaited(_closeThen(menu, () async { if (opener.mounted) await showPcDetails(opener, pc); }));
        }),
        ForgetPcIntent: IntentAction<ForgetPcIntent>((intent, menu) {
          Navigator.of(menu).pop();
          forgetPc(opener, pc);
        }),
      },
      child: MenuList(
        children: [
          if (pcNeedsPairing(pc))
            const MenuItem(
              key: ValueKey('home.pc.connect'),
              label: 'Connect',
              icon: Ico.monitorPlay,
              intent: _ConnectPcIntent(),
            ),
          const MenuItem(
            key: ValueKey('home.pc.rename'),
            label: 'Rename',
            icon: Ico.pencil,
            intent: RenamePcIntent(),
          ),
          const MenuItem(
            key: ValueKey('home.pc.details'),
            label: 'Details',
            icon: Ico.info,
            intent: ShowPcDetailsIntent(),
          ),
          const MenuItem(
            key: ValueKey('home.pc.forget'),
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

/// Phone: a sheet with the same actions.
Future<void> showPcActions(BuildContext context, RemotePc pc) {
  return showSheet<void>(
    context,
    (sheet) => Actions(
      actions: {
        _ConnectPcIntent: IntentAction<_ConnectPcIntent>(
          (intent, sheet) => _connectFrom(sheet, context, pc),
        ),
        RenamePcIntent: IntentAction<RenamePcIntent>((intent, sheet) {
          unawaited(_closeThen(sheet, () async { if (context.mounted) await renamePc(context, pc); }));
        }),
        ShowPcDetailsIntent: IntentAction<ShowPcDetailsIntent>((intent, sheet) {
          unawaited(_closeThen(sheet, () async { if (context.mounted) await showPcDetails(context, pc); }));
        }),
        ForgetPcIntent: IntentAction<ForgetPcIntent>((intent, sheet) {
          Navigator.of(sheet).pop();
          forgetPc(context, pc);
        }),
      },
      child: SheetSurface(
        children: [
          SheetHeader(pc.name),
          if (pcNeedsPairing(pc))
            const SheetItem(
              label: 'Connect',
              icon: Ico.monitorPlay,
              intent: _ConnectPcIntent(),
            ),
          const SheetItem(
            label: 'Rename',
            icon: Ico.pencil,
            intent: RenamePcIntent(),
          ),
          const SheetItem(
            label: 'Details',
            icon: Ico.info,
            intent: ShowPcDetailsIntent(),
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

/// The ID and the relay of [pc], to compare or copy.
Future<void> showPcDetails(BuildContext context, RemotePc pc) => showModalPanel<void>(
  context,
  (panel) => SingleChildScrollView(
    padding: const EdgeInsets.all(Space.xl),
    child: Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(pc.name, style: ts(panel.type.h3, panel.colors.textPrimary)),
        const Gap(Space.md),
        SettingsRow(label: 'PC ID', stack: true, trailing: CopyableText(pc.id)),
        SettingsRow(label: 'Relay', stack: true, trailing: CopyableText(pc.relay)),
        const Gap(Space.lg),
        const Button.secondary(label: 'Close', intent: DismissIntent()),
      ],
    ),
  ),
  width: Widths.form,
  shrink: true,
);

Future<void> forgetPc(BuildContext context, RemotePc pc) async {
  final controller = AppScope.of(context).controller;
  final yes = await showConfirm(
    context,
    title: 'Forget ${pc.name}?',
    message: 'Connecting again needs a new pairing.',
    confirmLabel: 'Forget',
    danger: true,
  );
  if (yes) await controller.act(Forget(pcId: pc.id));
}

/// Forgets [pcName] after a confirmation, then opens the pairing form.
Future<void> forgetAndPairAgain(
  BuildContext context, {
  required String pcId,
  required String pcName,
}) async {
  final controller = AppScope.of(context).controller;
  final yes = await showConfirm(
    context,
    title: 'Pair $pcName again?',
    message: 'This device forgets it first. Pairing needs a new code from the PC.',
    confirmLabel: 'Pair again',
    danger: true,
  );
  if (!yes) return;
  await controller.act(Forget(pcId: pcId));
  await controller.act(const StartPairing());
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

  /// The name is selected, so typing replaces it.
  @override
  void initState() {
    super.initState();
    _controller.selection = TextSelection(
      baseOffset: 0,
      extentOffset: widget.initial.length,
    );
    // The dialog's own autofocus does not win over the panel's focus, so the field asks once,
    // after the first frame.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) focusFirstField(context as Element);
    });
  }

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
          Field(
            controller: _controller,
            autofocus: true,
            onSubmitted: (text) => Navigator.of(context).pop(text),
          ),
          const Gap(Space.lg),
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: const [
              Button.secondary(label: 'Cancel', intent: DismissIntent()),
              Gap(Space.sm),
              Button.primary(label: 'Rename', intent: _SubmitRenameIntent()),
            ],
          ),
        ],
      ),
    ),
  );
}
