//! Two host log lines per admitted viewer session, naming the kind of app at the other end. For
//! the log only: nothing decides anything by the kind. The messages must not contain the tray's
//! markers `VIEWER_STARTED_MARKER` and `VIEWER_ENDED_MARKER`, which it looks for in every line.

use super::*;

/// The values of `client` in a viewer's first ctl `caps`.
const KINDS: [&str; 4] = ["web", "windows", "android-flutter", "android-native"];
/// A viewer that names no kind, or one this host does not know.
const UNKNOWN: &str = "unknown";

/// The kind a `caps` message names. Only the known values pass, so no text of the viewer's own
/// reaches the log.
pub(super) fn viewer_kind(caps: &str) -> &'static str {
    serde_json::from_str::<Value>(caps)
        .ok()
        .and_then(|value| {
            let named = value["client"].as_str()?;
            KINDS.into_iter().find(|kind| *kind == named)
        })
        .unwrap_or(UNKNOWN)
}

/// One admitted session. The end line is written on drop, so it also comes when the host's relay
/// connection ends without a word from the viewer.
pub(super) struct SessionLog {
    client: &'static str,
    session: String,
    started: Instant,
    transport: &'static str,
}

impl Drop for SessionLog {
    fn drop(&mut self) {
        tracing::info!(
            session = %self.session,
            client = self.client,
            duration_s = self.started.elapsed().as_secs(),
            transport = self.transport,
            "device session ended"
        );
    }
}

impl HostProtocol {
    /// Writes the start line, once per session and only for an admitted viewer.
    pub(super) fn begin_session_log(&mut self, client: &'static str) {
        if self.session_log.is_some() || !self.gate.admitted() {
            return;
        }
        // The log's own session id is set by the host loop a little later, so both lines carry it.
        let session = self.epoch.clone().unwrap_or_default();
        tracing::info!(session = %session, client, "device session started");
        self.session_log = Some(SessionLog {
            client,
            session,
            started: Instant::now(),
            transport: "none",
        });
    }

    /// Every app opens with its caps, which name it. One whose first message is another is logged
    /// all the same.
    pub(super) fn log_session_without_caps(&mut self, first: &[Event]) {
        let caps = |event: &Event| matches!(event, Event::Message { kind, .. } if kind == "caps");
        if !first.iter().any(caps) {
            self.begin_session_log(UNKNOWN);
        }
    }

    /// Called when a transport is ready for media: WSS latched or WebRTC bound. The last one
    /// before the end is the one logged. A bind that finishes after the fallback stays WSS.
    pub(super) fn note_transport(&mut self) {
        let mode = self.session.mode();
        if let Some(log) = self.session_log.as_mut() {
            log.transport = match mode {
                Some(dk_session::Mode::Wss) => "wss",
                Some(dk_session::Mode::WebRtc) => "webrtc",
                Some(dk_session::Mode::Unset) | None => return,
            };
        }
    }
}
