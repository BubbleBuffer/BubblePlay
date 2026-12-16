//! What one fake-relay connection does: the script a test hands to [`super::FakeRelay`].

use std::sync::Arc;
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
    Sealed(Arc<dyn Fn(&E2eKeys) -> Vec<Vec<u8>> + Send + Sync>),
}
