import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_intents.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import 'session_intents.dart';

/// The session's settings: what the pointer does and whether the stream metrics are shown. A
/// panel over the video; its intents are answered by the session screen's Actions.
Future<void> openSessionSettings(
  BuildContext context,
  ValueListenable<bool> diagnostics,
) => showModalPanel<void>(
  context,
  (panel) => _SessionSettings(diagnostics: diagnostics),
  width: AppSizes.settingsWidth,
  shrink: true,
);

class _SessionSettings extends StatelessWidget {
  const _SessionSettings({required this.diagnostics});

  final ValueListenable<bool> diagnostics;

  @override
  Widget build(BuildContext context) {
    final controller = AppScope.of(context).controller;
    return ListenableBuilder(
      listenable: Listenable.merge([controller, diagnostics]),
      builder: (context, _) {
        final session = controller.state?.session;
        return Padding(
          padding: const EdgeInsets.all(Space.xl),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      'Settings',
                      style: ts(context.type.h3, context.colors.textPrimary),
                    ),
                  ),
                  const IconBtn(
                    Ico.close,
                    semanticLabel: 'Close settings',
                    intent: DismissIntent(),
                  ),
                ],
              ),
              const SettingsHeading('Input', top: Space.lg),
              const Gap(Space.sm),
              SettingsRow(
                label: 'Pointer',
                trailing: Segmented<StreamMode>(
                  value: session?.mode ?? StreamMode.work,
                  options: const [
                    SegmentOption(value: StreamMode.work, label: 'Work'),
                    SegmentOption(value: StreamMode.game, label: 'Game'),
                  ],
                  intent: (mode) => ActIntent(SetMode(mode)),
                ),
              ),
              const SettingsHeading('Diagnostics', top: Space.lg),
              const Gap(Space.sm),
              SettingsRow(
                label: 'Stream metrics',
                trailing: OutlineButton(
                  label: diagnostics.value ? 'Hide' : 'Show',
                  intent: const ToggleDiagnosticsIntent(),
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}
