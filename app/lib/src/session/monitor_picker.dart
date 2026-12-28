import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_intents.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import 'session_intents.dart';

/// Opens the display picker of [session]; the picked monitor goes to the app controller.
Future<void> pickDisplay(BuildContext context, Session session) async {
  final monitors = session.monitors;
  if (monitors.isEmpty) return;
  final controller = AppScope.of(context).controller;
  final selected = session.monitor >= 0 && session.monitor < monitors.length
      ? monitors[session.monitor].selector
      : monitors.first.selector;
  await showPickerSheet<void>(
    context,
    (sheet) => Actions(
      actions: {
        SelectDisplayIntent: IntentAction<SelectDisplayIntent>((intent, context) {
          Navigator.of(context).pop();
          final index = monitors.indexWhere((m) => m.selector == intent.selector);
          if (index >= 0) controller.act(SetMonitor(index));
        }),
      },
      child: DisplayPicker(
        displays: [
          for (final monitor in monitors)
            DisplayInfo(
              id: monitor.selector,
              label: monitor.name,
              width: monitor.width,
              height: monitor.height,
              x: monitor.x,
              y: monitor.y,
              detail: monitor.refreshHz > 0 ? '${monitor.refreshHz} Hz' : null,
            ),
        ],
        selectedId: selected,
        subtitle: '${monitors.length} on ${session.pcName}',
        footer: session.followWindowAvailable ? const _FollowRow() : null,
        autofocus: true,
        intent: (display) => SelectDisplayIntent(display.id),
      ),
    ),
    desktopHeight: AppSizes.displayPicker,
  );
}

/// The web viewer's switch under the monitors; it reads the host's answer as it comes.
class _FollowRow extends StatelessWidget {
  const _FollowRow();

  @override
  Widget build(BuildContext context) {
    final controller = AppScope.of(context).controller;
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) => SettingsRow(
        label: 'Follow active window',
        trailing: Toggle(
          key: const ValueKey('session-follow-window'),
          value: controller.state?.session?.followWindow ?? false,
          semanticLabel: 'Follow active window',
          intent: (on) => ActIntent(SetFollowWindow(on)),
        ),
      ),
    );
  }
}
