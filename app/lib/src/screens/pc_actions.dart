import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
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

/// "Game, Today 09:12" for a PC that has been used, "Last seen 2 Oct" when only the time is known,
/// "Never connected" otherwise.
String pcLastText(RemotePc pc) {
  final mode = pc.lastMode;
  final seen = pc.lastSeen;
  if (mode != null) {
    return [mode == StreamMode.game ? 'Game' : 'Work', ?seen].join(', ');
  }
  return seen == null ? 'Never connected' : 'Last seen $seen';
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

/// Desktop: a popover under the more button with Rename and Forget.
Future<void> showPcMenu(BuildContext context, RemotePc pc) {
  final opener = context;
  return showPopover<void>(
    context,
    globalRectOf(context),
    (menu) => Actions(
      actions: {
        RenamePcIntent: IntentAction<RenamePcIntent>((intent, menu) {
          unawaited(_closeThen(menu, () async { if (opener.mounted) await renamePc(opener, pc); }));
        }),
        ForgetPcIntent: IntentAction<ForgetPcIntent>((intent, menu) {
          Navigator.of(menu).pop();
          forgetPc(opener, pc);
        }),
      },
      child: const MenuList(
        children: [
          MenuItem(
            key: ValueKey('home.pc.rename'),
            label: 'Rename',
            icon: Ico.pencil,
            intent: RenamePcIntent(),
          ),
          MenuItem(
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
          unawaited(_closeThen(sheet, () async { if (context.mounted) await renamePc(context, pc); }));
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

/// Gives the first text field below [root] the focus.
bool _focusFirstField(Element root) {
  var found = false;
  void visit(Element element) {
    if (found) return;
    final widget = element.widget;
    if (widget is EditableText) {
      widget.focusNode.requestFocus();
      found = true;
      return;
    }
    element.visitChildren(visit);
  }

  root.visitChildren(visit);
  return found;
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
      if (mounted) _focusFirstField(context as Element);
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
