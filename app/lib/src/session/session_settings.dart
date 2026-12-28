import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_intents.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import 'copy_report.dart';
import 'default_monitor.dart';
import 'phone_settings_section.dart';
import 'pointer_controls.dart';
import 'session_intents.dart';

/// The session's settings, in the web viewer's order: quality, input, the default monitor, the
/// stream metrics. A panel over the video; its intents are answered by the session screen's Actions.
Future<void> openSessionSettings(
  BuildContext context,
  ValueListenable<bool> diagnostics,
  String Function() report,
) => showModalPanel<void>(
  context,
  (panel) => _SessionSettings(diagnostics: diagnostics, report: report),
  width: AppSizes.settingsWidth,
  shrink: true,
);

class _SessionSettings extends StatelessWidget {
  const _SessionSettings({required this.diagnostics, required this.report});

  final ValueListenable<bool> diagnostics;

  /// The diagnostics report as it stands when Copy is pressed.
  final String Function() report;

  @override
  Widget build(BuildContext context) {
    final env = AppScope.of(context);
    final phone = env.phoneSettings;
    return ListenableBuilder(
      listenable: Listenable.merge([diagnostics, env.controller]),
      builder: (context, _) {
        final state = env.controller.state;
        final settings = state?.settings ?? const ViewerSettings();
        final session = state?.session;
        return SingleChildScrollView(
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
                  const Button.icon(
                    key: ValueKey('session-settings-close'),
                    Ico.close,
                    semanticLabel: 'Close settings',
                    intent: DismissIntent(),
                  ),
                ],
              ),
              if (phone != null) PhoneSettingsSection.connection(settings: phone),
              if (env.pointer case final pointer?) PointerSettingsSection(pointer: pointer),
              if (env.isWindows) ..._stream(settings, session),
              if (env.isWindows) ..._input(settings),
              if (!env.isWindows) ...[
                const SettingsHeading('Keyboard', top: Space.lg),
                _keyboardLock(settings, 'Capture keyboard shortcuts'),
              ],
              if (phone != null) ...[
                PhoneSettingsSection.display(
                  settings: phone,
                  monitors: session?.monitors ?? const [],
                  defaultMonitor: settings.defaultMonitor,
                ),
                PhoneSettingsSection.video(settings: phone),
              ],
              if (!env.isWindows) ...[
                const SettingsHeading('Clipboard', top: Space.lg),
                _autoCopy(settings),
              ],
              if (env.isWindows) ...[
                const SettingsHeading('Display', top: Space.lg),
                DefaultMonitorRow(saved: settings.defaultMonitor, monitors: session?.monitors ?? const []),
              ],
              const SettingsHeading('Diagnostics', top: Space.lg),
              SettingsRow(
                label: 'Stream metrics',
                trailing: Button.secondary(
                  key: const ValueKey('session-diagnostics-toggle'),
                  label: diagnostics.value ? 'Hide' : 'Show',
                  semanticLabel: '${diagnostics.value ? 'Hide' : 'Show'} stream metrics',
                  intent: const ToggleDiagnosticsIntent(),
                ),
              ),
              SettingsRow(
                label: 'Report',
                trailing: CopyReportButton(report: report),
              ),
            ],
          ),
        );
      },
    );
  }

  List<Widget> _stream(ViewerSettings settings, Session? session) => [
        const SettingsHeading('Stream', top: Space.lg),
        SettingsRow(
          label: 'Quality',
          trailing: SelectButton<Quality>(
            key: const ValueKey('session-quality'),
            title: 'Quality',
            value: session?.quality ?? settings.quality,
            options: Quality.values,
            labelOf: (quality) => quality.label,
            intent: (quality) => ActIntent(SetQuality(quality)),
          ),
        ),
      ];

  Widget _autoCopy(ViewerSettings settings) => SettingsRow(
        label: 'Copy from the PC automatically',
        trailing: Toggle(
          key: const ValueKey('session-auto-copy'),
          value: settings.clipboardAutoCopy,
          semanticLabel: 'Copy from the PC automatically',
          intent: (on) => ActIntent(SetAutoCopy(on)),
        ),
      );

  Widget _keyboardLock(ViewerSettings settings, String label) => SettingsRow(
        label: label,
        trailing: Toggle(
          key: const ValueKey('session-keyboard-lock'),
          value: settings.keyboardLock,
          semanticLabel: label,
          intent: (on) => ActIntent(SetKeyboardLock(on)),
        ),
      );

  List<Widget> _input(ViewerSettings settings) => [
        const SettingsHeading('Input', top: Space.lg),
        _keyboardLock(settings, 'Capture keyboard shortcuts in fullscreen'),
        _autoCopy(settings),
        SettingsRow(
          label: 'Scroll speed',
          trailing: SelectButton<ScrollSpeed>(
            key: const ValueKey('session-scroll-speed'),
            title: 'Scroll speed',
            value: settings.scrollSpeed,
            options: ScrollSpeed.values,
            labelOf: (speed) => speed.label,
            intent: (speed) => ActIntent(SetScrollSpeed(speed)),
          ),
        ),
      ];
}
