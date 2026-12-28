import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart';

import '../model/model.dart' show Monitor;
import 'default_monitor.dart';
import 'phone_settings.dart';

/// Keeps the session while the app is in the background, or not.
class SetStayConnectedIntent extends ValueIntent {
  const SetStayConnectedIntent(this.on);

  final bool on;

  @override
  List<Object?> get props => [on];
}

/// Opens sessions in full screen, or not.
class SetStartFullscreenIntent extends ValueIntent {
  const SetStartFullscreenIntent(this.on);

  final bool on;

  @override
  List<Object?> get props => [on];
}

/// Keeps the screen on during a session, or not.
class SetKeepScreenOnIntent extends ValueIntent {
  const SetKeepScreenOnIntent(this.on);

  final bool on;

  @override
  List<Object?> get props => [on];
}

/// Picks the codec of the picture.
class SetCodecIntent extends ValueIntent {
  const SetCodecIntent(this.codec);

  final StreamCodec codec;

  @override
  List<Object?> get props => [codec];
}

/// One heading of the phone's settings with its rows. The session's settings and the app's show
/// the same ones, each where it belongs in their order.
class PhoneSettingsSection extends StatelessWidget {
  const PhoneSettingsSection.connection({super.key, required this.settings, this.top = Space.lg})
      : _rows = _connection,
        _title = 'Connection',
        monitors = const [],
        defaultMonitor = null;

  /// [monitors] are the ones the PC lists now, [defaultMonitor] the selector of the saved one.
  const PhoneSettingsSection.display({
    super.key,
    required this.settings,
    this.monitors = const [],
    required this.defaultMonitor,
    this.top = Space.lg,
  })  : _rows = _display,
        _title = 'Display';

  const PhoneSettingsSection.video({super.key, required this.settings, this.top = Space.lg})
      : _rows = _video,
        _title = 'Video',
        monitors = const [],
        defaultMonitor = null;

  final PhoneSettings settings;
  final List<Monitor> monitors;
  final String? defaultMonitor;

  /// The space above the heading.
  final double top;
  final String _title;
  final List<Widget> Function(PhoneSettingsSection section, PhoneSettingsState now) _rows;

  void _tell(Future<void> call) => unawaited(call.catchError((_) {}));

  Future<void> _setCodec(BuildContext context, StreamCodec codec) async {
    if (!await settings.setCodec(codec) || !context.mounted) return;
    showToast(context, builder: (context, progress) => const ToastCard(title: 'Reconnecting with the new codec\u2026'));
  }

  @override
  Widget build(BuildContext context) => Actions(
        actions: {
          SetStayConnectedIntent: IntentAction<SetStayConnectedIntent>(
            (intent, _) => _tell(settings.setStayConnected(intent.on)),
          ),
          SetStartFullscreenIntent: IntentAction<SetStartFullscreenIntent>(
            (intent, _) => _tell(settings.setStartFullscreen(intent.on)),
          ),
          SetKeepScreenOnIntent: IntentAction<SetKeepScreenOnIntent>(
            (intent, _) => _tell(settings.setKeepScreenOn(intent.on)),
          ),
          SetCodecIntent: IntentAction<SetCodecIntent>((intent, _) => _tell(_setCodec(context, intent.codec))),
        },
        child: ValueListenableBuilder(
          valueListenable: settings.state,
          builder: (context, now, _) => Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [SettingsHeading(_title, top: top), ..._rows(this, now)],
          ),
        ),
      );

  static Widget _toggle(String key, String label, bool value, Intent Function(bool on) intent) => SettingsRow(
        label: label,
        trailing: Toggle(key: ValueKey(key), value: value, semanticLabel: label, intent: intent),
      );

  static List<Widget> _connection(PhoneSettingsSection section, PhoneSettingsState now) => [
        _toggle(
          'phone-stay-connected',
          'Stay connected in the background',
          now.stayConnected,
          SetStayConnectedIntent.new,
        ),
      ];

  static List<Widget> _display(PhoneSettingsSection section, PhoneSettingsState now) => [
        _toggle('phone-start-fullscreen', 'Start in full screen', now.startFullscreen, SetStartFullscreenIntent.new),
        _toggle('phone-keep-screen-on', 'Keep screen on', now.keepScreenOn, SetKeepScreenOnIntent.new),
        DefaultMonitorRow(
          saved: section.defaultMonitor,
          savedName: now.defaultMonitorName,
          monitors: section.monitors,
        ),
      ];

  static List<Widget> _video(PhoneSettingsSection section, PhoneSettingsState now) => [
        SettingsRow(
          label: 'Codec',
          trailing: SelectButton<StreamCodec>(
            key: const ValueKey('phone-codec'),
            title: 'Codec',
            value: now.codec,
            options: StreamCodec.values,
            labelOf: (codec) => codec.label,
            intent: SetCodecIntent.new,
          ),
        ),
      ];
}
