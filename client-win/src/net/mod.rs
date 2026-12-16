//! Windows client transports: `/ws` signaling and input, str0m WebRTC over
//! owned UDP, WSS v4 media and auto fallback, epoch gates and reconnects.
//!
//! The entry point is [`run`], called on an owned worker thread. The API is
//! documented in `F:/build/win-client-step1/net-api.md`.

mod approval;
mod clipboard;
mod config;
mod controls;
mod cursor_feed;
mod ctl_hook;
mod endpoint;
mod error;
mod events;
mod files;
mod gate;
mod guard;
mod input;
mod live;
mod media_e2e;
pub(crate) mod phase2;
mod previews;
mod protocol;
mod session;
mod shortcut;
mod stats;
mod timing;
mod tls;
pub(crate) mod webrtc;

#[cfg(test)]
mod cursor_contract_tests;
#[cfg(test)]
mod fake_relay;
#[cfg(test)]
mod integration_contract_tests;
#[cfg(test)]
mod media_control_contract_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod timing_contract_tests;

pub use clipboard::RemoteClipboard;
pub use files::{DropPoint, FileHub};
pub use config::{Codec, NetConfig, TransportChoice, ViewerAuth, AUTO_ICE_CHECKING_TIMEOUT};
/// Only the session tests build a monitor error by name.
#[cfg(test)]
pub use controls::MonitorError;
pub use controls::{ModeOutcome, MonitorEntry, PickOutcome, SessionControls};
pub use cursor_feed::CursorFeed;
pub use ctl_hook::{CtlLogEvent, CtlLogHook, CAP_CLIENT_LOGS};
pub use error::{approval_outcome, classify_connect_error, NetError, KEY_LOCKED};
pub use events::{DecoderFeedback, NetEvent, VideoFrame};
pub use guard::run_guarded;
pub use input::{InputLink, InputSnapshot};
pub use live::LiveControls;
pub use previews::{Ignored, MonitorPreview, MonitorPreviews, CAP_MONITOR_PREVIEWS};
pub use session::{pair, run};
pub use stats::{NetState, TransportStats};
pub use tls::init_tls;
