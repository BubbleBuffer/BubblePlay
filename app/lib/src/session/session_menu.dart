import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart';

import '../app.dart';
import '../app_intents.dart';
import '../app_tokens.dart';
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
        intent: ActIntent(CopyRemoteClipboard()),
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

/// Says on a phone that the connection is gone, unless the last frame already does.
class ConnectingNotice extends StatelessWidget {
  const ConnectingNotice(this.status, {super.key});

  final ConnectionStatus status;

  @override
  Widget build(BuildContext context) {
    final notice = Padding(
      padding: const EdgeInsets.fromLTRB(Space.md, Space.sm, Space.md, 0),
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: AppSizes.sessionNotice),
          child: NoticeBanner(kind: NoticeKind.attention, message: status.label),
        ),
      ),
    );
    final covers = AppScope.of(context).covers;
    if (covers == null) return notice;
    return ValueListenableBuilder(
      valueListenable: covers.frozen,
      builder: (context, frozen, _) => frozen == null ? notice : const SizedBox.shrink(),
    );
  }
}
