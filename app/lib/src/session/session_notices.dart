import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_intents.dart';
import '../model/model.dart';
import 'drop_notices.dart';
import 'files_panel.dart';
import 'game_hint.dart';
import 'secure_notice.dart';

/// The one notice the session shows, or null: the first that applies of the secure screen's card,
/// reconnecting, the session's notice, a large drop's progress, the PC's file offer on a phone and
/// the Game-mode hint.
Widget? sessionNotice(
  BuildContext context,
  Session session, {
  required bool keyboardLock,
}) {
  // A host that names the secure screen gets the web viewer's card.
  final secure = session.secure;
  if (secure != null) return secureNotice(secure);
  if (session.link is Reconnecting) {
    return const NoticeBanner(
      kind: NoticeKind.attention,
      message: 'Reconnecting\u2026',
      actions: [
        Button.secondary(
          key: ValueKey('session-retry'),
          label: 'Retry',
          intent: ActIntent(Retry()),
        ),
      ],
    );
  }
  final text = switch (session.notice) {
    SessionNotice.adminRequired =>
      'This window needs Admin mode \u2014 turn it on at the PC',
    SessionNotice.adminUnavailable => "Admin mode helper isn't responding",
    SessionNotice.secureDesktop => 'Secure screen open on the PC',
    null => null,
  };
  if (text != null) return NoticeBanner(kind: NoticeKind.attention, message: text);
  // The card of a large drop shows while the veil does not.
  if (session.files.dropProgress case final drop? when session.files.drag == null) {
    return dropCard(drop);
  }
  if (AppScope.of(context).phoneFiles != null) {
    if (session.files.offer case final offer?) return offerNotice(offer);
  }
  if (session.mode == StreamMode.game) {
    return GameHint(
      captured: session.captured,
      released: session.released,
      escapeHeld: AppScope.of(context).isWindows ? null : keyboardLock,
    );
  }
  return null;
}
