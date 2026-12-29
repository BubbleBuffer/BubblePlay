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

/// The phone's settings section and its rows. The session's settings and the app's show
/// the same ones, each in their own order.
class PhoneSettingsSection extends StatelessWidget {
  const PhoneSettingsSection({
    super.key,
    required this.settings,
    this.monitors = const [],
    this.defaultMonitor,
    this.top = Space.lg,
    this.extra = const [],
  });

  final PhoneSettings settings;

  /// The ones the PC lists now, and the selector of the saved one.
  final List<Monitor> monitors;
  final String? defaultMonitor;

  /// The space above the heading.
  final double top;

  /// Rows after the phone's own.
  final List<Widget> extra;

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
            children: [
              SettingsHeading('Session', top: top),
              DefaultMonitorRow(
                saved: defaultMonitor,
                savedName: now.defaultMonitorName,
                monitors: monitors,
              ),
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
              _toggle('phone-keep-screen-on', 'Keep screen on', now.keepScreenOn, SetKeepScreenOnIntent.new),
              _toggle('phone-start-fullscreen', 'Start in full screen', now.startFullscreen, SetStartFullscreenIntent.new),
              _toggle(
                'phone-stay-connected',
                'Stay connected in the background',
                now.stayConnected,
                SetStayConnectedIntent.new,
              ),
              ...extra,
            ],
          ),
        ),
      );

  static Widget _toggle(String key, String label, bool value, Intent Function(bool on) intent) => SettingsRow(
        label: label,
        trailing: Toggle(key: ValueKey(key), value: value, semanticLabel: label, intent: intent),
      );
}
