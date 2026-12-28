import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../model/model.dart';
import 'notice_intents.dart';

/// What the notice for a secure screen says, with the web viewer's wording
/// (`secureDesktopText` in `worker/public/receiver.js`).
({String title, String detail}) secureText(SecureDesktop secure) {
  final title = switch (secure.kind) {
    SecureKind.uac => 'Admin prompt open on the PC',
    SecureKind.lock => 'PC is locked',
    SecureKind.other => 'Secure screen open on the PC',
  };
  final error = secure.denyError;
  final detail = secure.denyPending
      ? 'Closing the prompt…'
      : error != null
          ? "Couldn't close the prompt ($error)."
          : !secure.view
              ? "BubblePlay can't show this screen. The stream resumes when it closes."
              : secure.input
                  ? (secure.kind == SecureKind.lock
                      ? 'You can sign in with the keyboard.'
                      : 'You can use it with mouse and keyboard.')
                  : (secure.kind == SecureKind.uac
                      ? 'View only. Turn on Admin mode on the PC to approve prompts.'
                      : 'View only. Turn on Admin mode on the PC to use it.');
  return (title: title, detail: detail);
}

/// The secure-desktop notice: the same title and detail as the web viewer, and Deny when the PC
/// offers it.
Widget secureNotice(SecureDesktop secure) {
  final text = secureText(secure);
  return NoticeBanner(
    kind: NoticeKind.attention,
    title: text.title,
    message: text.detail,
    actions: [
      if (secure.deny)
        const Button.secondary(
          key: ValueKey('session-deny-prompt'),
          label: 'Deny',
          semanticLabel: 'Deny prompt',
          intent: DenyPromptIntent(),
        ),
    ],
  );
}
