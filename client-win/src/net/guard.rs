//! [`run`] with a panic turned into an error, for session threads that would otherwise die
//! silently and leave the session looking like it is still connecting.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::Arc;

use super::session::run;
use super::{DecoderFeedback, NetConfig, NetError, NetEvent, TransportStats};

/// Same as [`run`], but a panic comes back as a [`NetError`].
pub fn run_guarded(
    config: NetConfig,
    events: SyncSender<NetEvent>,
    feedback: Receiver<DecoderFeedback>,
    stop: Arc<AtomicBool>,
    stats: Arc<TransportStats>,
) -> Result<(), NetError> {
    catch_unwind(AssertUnwindSafe(|| {
        run(config, events, feedback, stop, stats)
    }))
    .unwrap_or_else(|_| Err(NetError::Socket("the network thread panicked".to_owned())))
}
