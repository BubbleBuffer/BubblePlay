import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app_intents.dart';
import '../model/model.dart';
import 'chrome_regions.dart';
import 'notice_intents.dart';
import 'session_intents.dart';
import 'video_zoom.dart';

/// The session's open strip: monitors, pointer mode, shortcuts, files, sound, settings and Leave.
class SessionStrip extends StatelessWidget {
  const SessionStrip({
    super.key,
    required this.session,
    required this.zoom,
    required this.fullscreen,
  });

  final Session session;
  final VideoZoom zoom;
  final bool fullscreen;

  @override
  Widget build(BuildContext context) {
    // The web viewer's order: monitors, pointer mode, sound, settings; Leave closes the session.
    final next = session.mode == StreamMode.game
        ? StreamMode.work
        : StreamMode.game;
    final strip = EdgeStrip(
      pinLast: true,
      groups: [
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            const EdgeStripButton(
              key: ValueKey('session-monitors'),
              icon: Ico.monitor,
              label: 'Monitors',
              menu: true,
              intent: PickDisplayIntent(),
            ),
            EdgeStripButton(
              key: const ValueKey('session-mode'),
              icon: session.mode == StreamMode.game
                  ? Ico.gamepad
                  : Ico.pointer,
              label: _modeText(session.mode),
              selected: session.mode == StreamMode.game,
              intent: ActIntent(SetMode(next)),
            ),
            const EdgeStripButton(
              key: ValueKey('session-shortcuts'),
              icon: Ico.keyboard,
              label: 'Shortcuts',
              menu: true,
              intent: OpenShortcutsIntent(),
            ),
          ],
        ),
        if (zoom.zoomed)
          EdgeStripButton(
            key: const ValueKey('session-zoom-reset'),
            icon: Ico.zoomOut,
            label: zoom.chip,
            intent: const ResetZoomIntent(),
          ),
        if (session.files.capable)
          EdgeStripButton(
            key: const ValueKey('session-files'),
            icon: Ico.folder,
            label: 'Files',
            menu: true,
            signal: session.files.attention,
            intent: const OpenFilesIntent(),
          ),
        if (session.clipboardPending)
          const EdgeStripButton(
            key: ValueKey('session-copy-clipboard'),
            icon: Ico.copy,
            label: 'Copy',
            semanticLabel: 'Copy remote clipboard',
            intent: CopyClipboardIntent(),
          ),
        if (session.audioControlsAvailable)
          EdgeStripButton(
            key: const ValueKey('session-sound'),
            icon: Ico.volume,
            label: session.audio ? 'Mute' : 'Unmute',
            selected: !session.audio,
            intent: const ToggleAudioIntent(),
          ),
        EdgeStripButton(
          key: const ValueKey('session-fullscreen'),
          icon: fullscreen ? Ico.minimize2 : Ico.maximize,
          label: fullscreen ? 'Exit fullscreen' : 'Fullscreen',
          selected: fullscreen,
          intent: const ToggleFullscreenIntent(),
        ),
        const EdgeStripButton(
          key: ValueKey('session-settings'),
          icon: Ico.slidersHorizontal,
          label: 'Settings',
          intent: OpenSessionSettingsIntent(),
        ),
        const EdgeStripButton(
          key: ValueKey('session-leave'),
          icon: Ico.logOut,
          label: 'Leave',
          intent: ActIntent(Disconnect()),
        ),
      ],
    );
    // The strip fits the width it gets and scrolls when the controls do not.
    return ChromeRegion(child: strip);
  }
}

/// "Work" or "Game": what the stream is set up for.
String _modeText(StreamMode mode) => mode == StreamMode.game ? 'Game' : 'Work';
