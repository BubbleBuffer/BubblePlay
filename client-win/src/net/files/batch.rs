//! What the PC has been told about an upload batch: the sealed `file-batch` announcement, its
//! acknowledgement (one retry after `not-ready`), cancellation and re-announcing on a new epoch.

use std::time::{Duration, Instant};

use super::dest::Dest;
use super::engine::Engine;
use super::wire;

const ACK_WAIT: Duration = Duration::from_secs(10);
const NOT_READY_RETRY: Duration = Duration::from_millis(500);

/// Where a batch stands with the PC: announced, then admitted before any OFFER.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Announce {
    New,
    Sent,
    Retry,
    Acked,
}

pub(super) struct Batch {
    pub(super) files: Vec<wire::Announced>,
    pub(super) dest: Dest,
    pub(super) announce: Announce,
    pub(super) deadline: Option<Instant>,
    pub(super) retry_at: Option<Instant>,
    pub(super) retried: bool,
    pub(super) cancel_sent: bool,
    /// Let go (by dropping) at the PC's first ACCEPT, or when the batch goes.
    pub(super) hold: Option<super::dest::ViewHold>,
}

impl Engine {
    pub(super) fn admitted(&mut self, id: &str) -> bool {
        let Some(batch) = self.batches.get_mut(id) else {
            return false;
        };
        match batch.announce {
            Announce::Acked => true,
            Announce::New => {
                let message = wire::batch_message(id, batch.dest, &batch.files);
                self.shared.push_outbound(message);
                batch.announce = Announce::Sent;
                batch.deadline = Some(Instant::now() + ACK_WAIT);
                false
            }
            Announce::Sent | Announce::Retry => false,
        }
    }

    /// The PC's `file-batch-ack`.
    pub(super) async fn on_batch_ack(&mut self, ack: wire::BatchAck) {
        let Some(batch) = self.batches.get_mut(&ack.batch_id) else {
            return;
        };
        if batch.announce != Announce::Sent {
            return;
        }
        if !ack.ok && ack.error.as_deref() == Some("not-ready") && !batch.retried {
            // The PC has not bound this viewer yet (session start): ask once more shortly.
            batch.retried = true;
            batch.announce = Announce::Retry;
            batch.retry_at = Some(Instant::now() + NOT_READY_RETRY);
        } else if ack.ok {
            batch.announce = Announce::Acked;
            self.pump().await;
        } else {
            let code = ack.error.unwrap_or_else(|| "unannounced".to_owned());
            self.fail_batch(&ack.batch_id, &code);
            self.pump().await;
        }
    }

    pub(super) async fn batch_timers(&mut self, now: Instant) {
        let mut due = Vec::new();
        for (id, batch) in &mut self.batches {
            if batch.announce == Announce::Sent && batch.deadline.is_some_and(|at| now >= at) {
                due.push((id.clone(), true));
            } else if batch.announce == Announce::Retry
                && batch.retry_at.is_some_and(|at| now >= at)
            {
                batch.announce = Announce::New;
                due.push((id.clone(), false));
            }
        }
        for (id, timed_out) in &due {
            if *timed_out {
                self.fail_batch(id, "timeout");
            }
        }
        if !due.is_empty() {
            self.pump().await;
        }
    }

    /// Tell the PC (once) to drop an announced batch: its slot is freed and nothing of it is
    /// saved later.
    pub(super) fn cancel_on_pc(&mut self, id: &str) {
        let Some(batch) = self.batches.get_mut(id) else {
            return;
        };
        let known = matches!(batch.announce, Announce::Sent | Announce::Acked);
        if known && !batch.cancel_sent {
            batch.cancel_sent = true;
            self.shared.push_outbound(wire::batch_cancel_message(id));
        }
    }

    /// The batch was refused or never answered: none of its queued files goes out.
    pub(super) fn fail_batch(&mut self, id: &str, code: &str) {
        self.cancel_on_pc(id);
        self.batches.remove(id);
        let (gone, keep) = std::mem::take(&mut self.ups)
            .into_iter()
            .partition(|job| job.batch == id);
        self.ups = keep;
        for job in gone {
            self.shared.fail(job.row, code);
        }
    }

    /// A file of the batch stopped: the PC drops the batch, so its queued files do not go out.
    pub(super) fn abandon_batch(&mut self, id: &str, code: &str) {
        self.cancel_on_pc(id);
        self.batches.remove(id);
        let (gone, keep) = std::mem::take(&mut self.ups)
            .into_iter()
            .partition(|job| job.batch == id);
        self.ups = keep;
        for job in gone {
            self.finish_row(job.row, false, Some(code));
        }
        let (gone, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.offered)
            .into_iter()
            .partition(|active| active.job.batch == id);
        self.offered = keep.into();
        let settled = std::mem::take(&mut self.settling);
        let (gone_settled, keep): (Vec<_>, Vec<_>) = settled
            .into_iter()
            .partition(|active| active.job.batch == id);
        self.settling = keep;
        for active in gone.into_iter().chain(gone_settled) {
            self.finish_row(active.job.row, false, Some(code));
        }
    }

    /// A new `/ws` epoch: the host forgot the announced batches, so untouched ones are
    /// announced again; one that already sent a file cannot be completed any more.
    pub(super) fn reannounce(&mut self, id: &str) {
        let started = self
            .up
            .as_ref()
            .is_some_and(|active| active.job.batch == id);
        let Some(batch) = self.batches.get_mut(id) else {
            return;
        };
        if started {
            return;
        }
        batch.announce = Announce::New;
        batch.retried = false;
        batch.cancel_sent = false;
    }
}
