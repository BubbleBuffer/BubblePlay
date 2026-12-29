import '../model/model.dart';

/// What the session tab says about the connection, as the web viewer's status does.
class ConnectionStatus {
  const ConnectionStatus(this.label, {required this.live});

  final String label;

  /// The stream is up; the mark in front of the label is the accent colour.
  final bool live;
}

/// The one status line for the session: the secure desktop while the PC shows one, otherwise
/// whether the stream is up or being re-established.
ConnectionStatus connectionStatus(Session session) {
  final link = session.link;
  if (link is Reconnecting) {
    return const ConnectionStatus('Reconnecting\u2026', live: false);
  }
  if (link is Connecting) {
    return switch (link.stage) {
      ConnectStage.relay =>
        const ConnectionStatus('Connecting\u2026', live: false),
      ConnectStage.pc =>
        const ConnectionStatus('Waiting for the PC\u2026', live: false),
      ConnectStage.video =>
        const ConnectionStatus('Starting video\u2026', live: false),
    };
  }
  if (session.notice == SessionNotice.secureDesktop) {
    return const ConnectionStatus('Secure desktop', live: true);
  }
  return const ConnectionStatus('Connected', live: true);
}
