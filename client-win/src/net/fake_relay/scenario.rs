//! What one fake-relay connection does: the script a test hands to [`super::FakeRelay`].

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bp_device_key::phase2::E2eKeys;

/// What one accepted connection does. Connections use scenarios in order; the
/// last one repeats.
#[derive(Clone, Default)]
pub(crate) struct Scenario {
    /// `mediaEpoch` sent in the `/ws` hello-ok.
    pub epoch: String,
    /// Answer the `/ws` hello with `{"type":"error","message":...}` and close.
    pub signal_error: Option<String>,
    /// Refuse the WebSocket upgrade with this HTTP status.
    pub refuse: Option<u16>,
    /// Stop answering on `/ws` after hello-ok, keeping the socket open.
    pub signal_silent: bool,
    /// Refuse the viewer after its proof (close 1008, as for a key not admitted).
    pub refuse_viewer: bool,
    /// Value of `present` in the `media-peer` sent after the media hello-ok.
    pub host_present: bool,
    /// Sent on `/media-ws`, in order, after the media hello-ok and `media-peer`.
    pub media: Vec<Step>,
    /// Stop answering on `/media-ws` after `media`, keeping the socket open.
    pub media_silent: bool,
    /// The PC never answers `auth-hello`.
    pub no_auth_host: bool,
    /// The PC's caps in its first `ctl` message; `None` sends both mandatory caps.
    pub pc_caps: Option<Vec<String>>,
    /// The PC answers the viewer's caps with a `ctl` error (`code`, `message`) instead.
    pub pc_error: Option<(String, String)>,
    /// A pairing hello (with `pair`) gets a pairing-mode `hello-ok`; then the PC sends its
    /// `pair-proof` for this code, followed by `pair-done` (true) or `pair-denied` (false).
    pub pair: Option<(String, bool)>,
    /// Close `/ws` with this code once the viewer sent its first-frame request (it is
    /// then in its session loop).
    pub close_in_session: Option<u16>,
    /// The PC skips one `ctl` sequence number before its first message (a seq gap).
    pub pc_ctl_gap: bool,
    /// ctl messages the PC sends after its caps, in order: a `Text` is a JSON body, a `Pause`
    /// waits while still reading what the viewer sends. Ask-first access scripts its `approval`
    /// answers here.
    pub pc_after_caps: Vec<Step>,
}

impl Scenario {
    pub(crate) fn new(epoch: &str) -> Self {
        Self {
            epoch: epoch.to_owned(),
            ..Self::default()
        }
    }
}

#[derive(Clone)]
pub(crate) enum Step {
    Binary(Vec<u8>),
    Text(String),
    Pause(Duration),
    /// Binary messages built from the session's relay end-to-end keys when the step runs (an
    /// open record and sealed records, or tampered ones).
    Sealed(Sealer),
}

/// What a [`Step::Sealed`] runs: the messages to send for the session's keys.
pub(crate) type Sealer = Arc<dyn Fn(&E2eKeys) -> Vec<Vec<u8>> + Send + Sync>;

/// The relay end-to-end keys of the latest `/ws` handshake, read by [`Step::Sealed`].
pub(crate) type E2eSlot = Arc<Mutex<Option<Arc<E2eKeys>>>>;

/// The messages a [`Step::Sealed`] sends: none when no handshake has run.
pub(super) fn sealed(
    make: &(dyn Fn(&E2eKeys) -> Vec<Vec<u8>> + Send + Sync),
    slot: &E2eSlot,
) -> Vec<Vec<u8>> {
    let keys = slot.lock().unwrap().clone();
    keys.map(|keys| make(&keys)).unwrap_or_default()
}

/// What the relay saw from the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Logged {
    /// A WebSocket upgrade request (accepted or refused).
    Connect {
        path: String,
        query: String,
        origin: Option<String>,
        cookie: Option<String>,
    },
    /// A text message from the client on `path`: plaintext, or the opened body of a `ctl`.
    Text { path: String, text: String },
    /// A device-key message from the client: auth-*, pair-*, and the viewer's `caps`.
    Auth { path: String, text: String },
    /// A binary message from the client (never expected).
    Binary { path: String },
    /// The client sent a close frame on `path`.
    Closed { path: String },
}

impl Logged {
    /// A socket ended: a close frame is logged, a broken link is not. Always `None`.
    pub(super) fn end<T>(closed: bool, path: &str, log: &Sender<Logged>) -> Option<T> {
        if closed {
            let path = path.to_owned();
            log.send(Logged::Closed { path }).ok();
        }
        None
    }
}
