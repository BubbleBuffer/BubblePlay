import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart';

import '../app_intents.dart';
import '../model/model.dart';
import 'connection_status.dart';
import 'session_intents.dart';

/// The menu of a phone's key bar: what the strip has beyond the bar's own buttons.
List<Widget> sessionMenu(Session session, ConnectionStatus status, {required bool fullscreen}) {
  final game = session.mode == StreamMode.game;
  return [
    MenuHeader('${session.pcName} \u00b7 ${status.label}'),
    if (session.files.capable)
      const MenuItem(
        key: ValueKey('session-files'),
        icon: Ico.folder,
        label: 'Files',
        closesMenu: true,
        intent: OpenFilesIntent(),
      ),
    if (session.clipboardPending)
      const MenuItem(
        key: ValueKey('session-copy-clipboard'),
        icon: Ico.copy,
        label: 'Copy remote clipboard',
        closesMenu: true,
        intent: CopyClipboardIntent(),
      ),
    MenuItem(
      key: const ValueKey('session-mode'),
      icon: game ? Ico.pointer : Ico.gamepad,
      label: 'Switch to ${game ? 'Work' : 'Game'}',
      closesMenu: true,
      intent: ActIntent(SetMode(game ? StreamMode.work : StreamMode.game)),
    ),
    if (session.audioControlsAvailable)
      MenuItem(
        key: const ValueKey('session-sound'),
        icon: Ico.volume,
        label: session.audio ? 'Mute' : 'Unmute',
        closesMenu: true,
        intent: const ToggleAudioIntent(),
      ),
    MenuItem(
      key: const ValueKey('session-fullscreen'),
      icon: fullscreen ? Ico.minimize2 : Ico.maximize,
      label: fullscreen ? 'Exit fullscreen' : 'Fullscreen',
      closesMenu: true,
      intent: const ToggleFullscreenIntent(),
    ),
    const MenuItem(
      key: ValueKey('session-settings'),
      icon: Ico.slidersHorizontal,
      label: 'Settings',
      closesMenu: true,
      intent: OpenSessionSettingsIntent(),
    ),
    const MenuSeparator(),
    const MenuItem(
      key: ValueKey('session-leave'),
      icon: Ico.logOut,
      label: 'Leave',
      danger: true,
      closesMenu: true,
      intent: ActIntent(Disconnect()),
    ),
  ];
}
