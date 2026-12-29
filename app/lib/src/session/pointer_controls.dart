import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart';

import 'echo.dart';
import 'session_intents.dart';
import 'session_pointer.dart';

/// Answers the pointer settings of a session on a phone.
class PointerActions extends StatelessWidget {
  const PointerActions({super.key, required this.pointer, required this.child});

  final SessionPointer pointer;
  final Widget child;

  void _tell(Future<void> call) => unawaited(call.catchError((_) {}));

  @override
  Widget build(BuildContext context) => Actions(
        actions: {
          SetTouchModeIntent: IntentAction<SetTouchModeIntent>(
            (intent, context) => _tell(pointer.setMode(intent.mode)),
          ),
          SetPointerSpeedIntent: IntentAction<SetPointerSpeedIntent>(
            (intent, context) => _tell(pointer.setSpeed(intent.speed)),
          ),
          SetTapToClickIntent: IntentAction<SetTapToClickIntent>(
            (intent, context) => _tell(pointer.setTapToClick(intent.on)),
          ),
        },
        child: child,
      );
}

/// The key bar's switch between trackpad and direct touch. The icon is the mode that is on.
class TouchModeButton extends StatelessWidget {
  const TouchModeButton({super.key, required this.pointer});

  final SessionPointer pointer;

  static String _said(TouchMode mode) => switch (mode) {
        TouchMode.trackpad => '${mode.label}: drag anywhere to move the pointer',
        TouchMode.direct => '${mode.label}: tap where you want to click',
      };

  Future<void> _set(BuildContext context, TouchMode mode) async {
    final echo = EchoScope.of(context);
    try {
      await pointer.setMode(mode);
    } catch (_) {
      return;
    }
    echo?.say(_said(mode));
  }

  @override
  Widget build(BuildContext context) => PointerActions(
        pointer: pointer,
        child: Actions(
          actions: {
            SetTouchModeIntent: IntentAction<SetTouchModeIntent>(
              (intent, context) => unawaited(_set(context, intent.mode)),
            ),
          },
          child: ValueListenableBuilder(
            valueListenable: pointer.settings,
            builder: (context, settings, _) {
              final direct = settings.mode == TouchMode.direct;
              return EdgeStripButton(
                key: const ValueKey('session-touch-mode'),
                icon: direct ? Ico.hand : Ico.pointerClick,
                label: direct ? 'Touch' : 'Trackpad',
                semanticLabel: 'Touch mode, ${settings.mode.label}',
                intent: SetTouchModeIntent(direct ? TouchMode.trackpad : TouchMode.direct),
              );
            },
          ),
        ),
      );
}

/// The touch section of the session's settings.
class PointerSettingsSection extends StatelessWidget {
  const PointerSettingsSection({super.key, required this.pointer});

  final SessionPointer pointer;

  @override
  Widget build(BuildContext context) => PointerActions(
        pointer: pointer,
        child: ValueListenableBuilder(
          valueListenable: pointer.settings,
          builder: (context, settings, _) => Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              const SettingsHeading('Touch', top: Space.lg),
              // The full width: beside a label the two names overflow a phone at large text.
              Segmented<TouchMode>(
                key: const ValueKey('session-touch-mode-setting'),
                value: settings.mode,
                options: [for (final mode in TouchMode.values) SegmentOption(value: mode, label: mode.label)],
                expand: true,
                intent: SetTouchModeIntent.new,
              ),
              SettingsRow(
                label: 'Pointer speed',
                trailing: Text(
                  '${settings.speed} / ${PointerSettings.maxSpeed}',
                  style: ts(context.type.ui, context.colors.textSecondary),
                ),
              ),
              BbSlider(
                key: const ValueKey('session-pointer-speed'),
                value: settings.speed.toDouble(),
                min: PointerSettings.minSpeed.toDouble(),
                max: PointerSettings.maxSpeed.toDouble(),
                divisions: PointerSettings.maxSpeed - PointerSettings.minSpeed,
                semanticLabel: 'Pointer speed',
                intent: (speed) => SetPointerSpeedIntent(speed.round()),
              ),
              SettingsRow(
                label: 'Tap to click',
                trailing: Toggle(
                  key: const ValueKey('session-tap-to-click'),
                  value: settings.tapToClick,
                  semanticLabel: 'Tap to click',
                  intent: SetTapToClickIntent.new,
                ),
              ),
            ],
          ),
        ),
      );
}
