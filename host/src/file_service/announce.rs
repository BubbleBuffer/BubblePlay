//! Admitting a batch announcement, including one that arrives in parts.

use std::sync::Mutex;
use std::time::Instant;

use tracing::warn;

use super::{lock, Shared};
use crate::file_control::{file_batch_ack_message, BatchAnnouncement};

impl Shared {
    /// Admits an announced batch for the bound viewer; `not-ready` before one is bound.
    pub(super) fn announce(&mut self, announcement: BatchAnnouncement) -> Result<(), &'static str> {
        if self.epoch.is_none() {
            return Err("not-ready");
        }
        self.auth.announce(announcement, Instant::now())
    }
}

/// Handles one part of a `file-batch`; `None` while the batch has parts left.
pub(super) fn batch_part(
    shared: &Mutex<Shared>,
    part: BatchAnnouncement,
    from: usize,
    total: usize,
) -> Option<String> {
    let batch_id = part.batch_id.clone();
    let last = from + part.files.len() == total;
    let mut state = lock(shared);
    let pending = state.pending_batch.take();
    let joined = if from == 0 {
        Some(part)
    } else {
        pending
            .filter(|pending| {
                pending.batch_id == part.batch_id
                    && pending.purpose == part.purpose
                    && pending.drop == part.drop
                    && pending.files.len() == from
            })
            .map(|mut pending| {
                pending.files.extend(part.files);
                pending
            })
    };
    if !last {
        state.pending_batch = joined;
        return None;
    }
    let refusal = match joined {
        Some(batch) => state.announce(batch).err(),
        None => Some("not-ready"),
    };
    if let Some(reason) = refusal {
        warn!(reason, "file batch announcement refused");
    }
    Some(file_batch_ack_message(&batch_id, refusal))
}
