import 'package:bb_files/bb_files.dart' show FilesException;
import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_tokens.dart';
import '../feedback/feedback_controller.dart';
import '../logging/app_log.dart';
import '../model/model.dart';
import '../session/phone_settings_section.dart';
import '../update/update_channel.dart';
import 'key_export.dart';
import 'key_passphrase_row.dart';
import 'key_removal.dart';

/// The app version shown in About.
const appVersion = '0.1.0';

/// Picks the theme by name: System, Light or Dark.
class SetThemeIntent extends ValueIntent {
  const SetThemeIntent(this.name);

  final String name;

  @override
  List<Object?> get props => [name];
}

/// Turns the automatic update check on or off.
class SetAutoUpdateIntent extends ValueIntent {
  const SetAutoUpdateIntent(this.on);

  final bool on;

  @override
  List<Object?> get props => [on];
}

/// Turns Admin mode on or off at this PC.
class SetAdminModeIntent extends ValueIntent {
  const SetAdminModeIntent(this.on);

  final bool on;

  @override
  List<Object?> get props => [on];
}

/// Opens the "Report a problem" sheet.
class ShowFeedbackIntent extends Intent {
  const ShowFeedbackIntent();
}

/// Settings: this device's key (ID, where it lives, export) and the theme choice. Desktop gets a
/// modal panel; a phone gets a full page. Both show the same body.
Future<void> openSettings(BuildContext context, AppState state) {
  final device = state.thisDevice;
  final body = _SettingsBody(deviceId: device.id, keyPath: device.keyPath);
  if (context.sizeClass.isCompact) {
    return pushScreen<void>(
      context,
      (page) => ScreenScaffold(title: 'Settings', body: body),
      name: 'settings',
    );
  }
  return showModalPanel<void>(
    context,
    (panel) => _SettingsPanel(body: body),
    width: AppSizes.settingsWidth,
    height: AppSizes.settingsMaxHeight,
    shrink: true,
  );
}

/// The desktop panel: title, close button, and the body.
class _SettingsPanel extends StatelessWidget {
  const _SettingsPanel({required this.body});

  final Widget body;

  @override
  Widget build(BuildContext context) => Column(
    mainAxisSize: MainAxisSize.min,
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Padding(
        padding: const EdgeInsets.fromLTRB(
          Space.xl,
          Space.xl,
          Space.xl,
          Space.xxs,
        ),
        child: Row(
          children: [
            Expanded(
              child: Text(
                'Settings',
                style: ts(context.type.h3, context.colors.textPrimary),
              ),
            ),
            const Button.icon(
              Ico.close,
              semanticLabel: 'Close',
              intent: DismissIntent(),
            ),
          ],
        ),
      ),
      Flexible(child: body),
    ],
  );
}

class _SettingsBody extends StatefulWidget {
  const _SettingsBody({required this.deviceId, required this.keyPath});

  final String deviceId;
  final String keyPath;

  @override
  State<_SettingsBody> createState() => _SettingsBodyState();
}

class _SettingsBodyState extends State<_SettingsBody> {
  /// Set when the key could not be written out; shown under the export row.
  bool _exportFailed = false;

  Future<void> _export() async {
    setState(() => _exportFailed = false);
    bool saved;
    try {
      saved = await exportKeyFile(context);
    } catch (e) {
      final cause = e is FilesException ? e.cause ?? e : e;
      AppLog.error('Settings', 'Key export failed', error: cause);
      if (mounted) setState(() => _exportFailed = true);
      return;
    }
    if (!mounted || !saved) return;
    showToast(
      context,
      builder: (context, progress) => const ToastCard(title: 'Key file saved'),
    );
  }

  @override
  Widget build(BuildContext context) {
    final env = AppScope.of(context);
    final compact = context.sizeClass.isCompact;
    final theme = env.theme;
    final updates = env.updates;
    final phone = env.phoneSettings;
    return Actions(
      actions: {
        ExportKeyIntent: IntentAction<ExportKeyIntent>(
          (intent, context) => _export(),
        ),
        SetThemeIntent: IntentAction<SetThemeIntent>(
          (intent, context) => theme?.value = _themeBrightness(intent.name),
          enabled: (intent) => theme != null,
        ),
        ShowFeedbackIntent: IntentAction<ShowFeedbackIntent>(
          (intent, context) => showFeedbackSheet(context),
        ),
        SetAutoUpdateIntent: IntentAction<SetAutoUpdateIntent>(
          (intent, context) => updates?.setAutoCheck(intent.on),
          enabled: (intent) => updates != null,
        ),
        SetAdminModeIntent: IntentAction<SetAdminModeIntent>(
          (intent, context) => updates?.setAdminMode(intent.on),
          enabled: (intent) => updates != null && !updates.state.value.adminPending,
        ),
      },
      child: ListView(
        shrinkWrap: !compact,
        padding: EdgeInsets.all(compact ? Layout.gutter : Space.xl),
        children: [
          const SettingsHeading('This device'),
          const Gap(Space.sm),
          SettingsRow(
            label: 'Device ID',
            stack: compact,
            trailing: SizedBox(
              width: compact ? null : AppSizes.settingsValue,
              child: CopyableText(widget.deviceId),
            ),
          ),
          SettingsRow(label: 'Key file', description: widget.keyPath),
          if (env.passphrase case final passphrase?) KeyPassphraseRow(passphrase: passphrase),
          SettingsRow(
            label: 'Export key',
            trailing: const Button.secondary(
              label: 'Export',
              semanticLabel: 'Export key',
              intent: ExportKeyIntent(),
            ),
          ),
          if (_exportFailed) ...[
            const Gap(Space.md),
            const NoticeBanner(
              kind: NoticeKind.danger,
              message: 'The key could not be exported.',
            ),
          ],
          if (env.passphrase != null)
            const SettingsRow(label: 'Remove key', trailing: RemoveKeyButton()),
          if (updates != null)
            ValueListenableBuilder<UpdateState>(
              valueListenable: updates.state,
              builder: (context, update, _) => update.adminMode == null
                  ? const SizedBox.shrink()
                  : Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        const SettingsHeading('This PC', top: Space.xl),
                        const Gap(Space.sm),
                        SettingsRow(
                          label: 'Admin mode',
                          trailing: Toggle(
                            key: const ValueKey('settings.adminMode'),
                            value: update.adminMode ?? false,
                            semanticLabel: 'Admin mode',
                            intent: SetAdminModeIntent.new,
                          ),
                        ),
                        if (update.adminFailed) ...[
                          const Gap(Space.md),
                          NoticeBanner(
                            kind: NoticeKind.danger,
                            message: switch (update.adminFailedReason) {
                              'session' => 'Admin mode was not switched: a session is active.',
                              'installer' => 'Admin mode was not switched: an installer is already running.',
                              _ => 'Admin mode was not switched: no release could be downloaded.',
                            },
                          ),
                        ],
                      ],
                    ),
            ),
          if (phone != null) ...[
            PhoneSettingsSection.connection(settings: phone, top: Space.xl),
            ListenableBuilder(
              listenable: env.controller,
              builder: (context, _) => PhoneSettingsSection.display(
                settings: phone,
                defaultMonitor: env.controller.state?.settings.defaultMonitor,
                top: Space.xl,
              ),
            ),
            PhoneSettingsSection.video(settings: phone, top: Space.xl),
          ],
          if (theme != null) ...[
            const SettingsHeading('Appearance', top: Space.xl),
            const Gap(Space.sm),
            SettingsRow(
              label: 'Theme',
              trailing: ValueListenableBuilder<Brightness?>(
                valueListenable: theme,
                builder: (context, value, _) => SelectButton<String>(
                  value: _themeName(value),
                  options: const ['System', 'Light', 'Dark'],
                  labelOf: (name) => name,
                  intent: SetThemeIntent.new,
                ),
              ),
            ),
          ],
          if (updates != null)
            ValueListenableBuilder<UpdateState>(
              valueListenable: updates.state,
              builder: (context, update, _) => update.phase == UpdatePhase.unavailable
                  ? const SizedBox.shrink()
                  : Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        const SettingsHeading('Updates', top: Space.xl),
                        const Gap(Space.sm),
                        SettingsRow(
                          label: 'Check for updates automatically',
                          trailing: Toggle(
                            key: const ValueKey('settings.autoUpdate'),
                            value: update.autoCheck,
                            semanticLabel: 'Check for updates automatically',
                            intent: SetAutoUpdateIntent.new,
                          ),
                        ),
                      ],
                    ),
            ),
          const SettingsHeading('About', top: Space.xl),
          const Gap(Space.sm),
          SettingsRow(
            label: 'Version',
            trailing: Text(
              appVersion,
              style: ts(context.type.ui, context.colors.textSecondary),
            ),
          ),
          SettingsRow(
            label: 'Source code',
            stack: compact,
            trailing: Text(
              'github.com/BubbleBuffer/BubblePlay',
              style: ts(context.type.ui, context.colors.textSecondary),
            ),
          ),
          const SettingsRow(
            label: 'Stored on this device',
            description: 'The key and the list of PCs never leave this device.',
          ),
          const SettingsHeading('Support', top: Space.xl),
          const Gap(Space.sm),
          SettingsRow(
            label: 'Report a problem',
            description: 'Send a note with the recent logs from this device.',
            trailing: const Button.secondary(
              label: 'Report',
              semanticLabel: 'Report a problem',
              intent: ShowFeedbackIntent(),
            ),
          ),
        ],
      ),
    );
  }
}

String _themeName(Brightness? value) => switch (value) {
  null => 'System',
  Brightness.light => 'Light',
  Brightness.dark => 'Dark',
};

Brightness? _themeBrightness(String name) => switch (name) {
  'Light' => Brightness.light,
  'Dark' => Brightness.dark,
  _ => null,
};
