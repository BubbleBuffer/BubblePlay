//! Sending the files of a drop: every file is offered before any content goes out, as the web
//! viewer does it. The PC starts the drop once it holds the whole set and answers each offer then;
//! the files' contents follow one after the other, and the PC answers them all when the drop ends.

use std::fs::File;
use std::time::{Duration, Instant};

use crate::model::files::{FileDirection, FilePurpose, FileState};

use super::dest::Dest;
use super::engine::Engine;
use super::hash::Sha256;
use super::upload::{ActiveUp, UpJob};
use super::{wire, Seed};

/// A drop the PC has held this long without an answer is waiting on a person at the PC.
const WAITING_DROP: Duration = Duration::from_secs(5);

impl Engine {
    pub(super) fn active_for(
        &mut self,
        job: UpJob,
        hasher: Sha256,
        pipelined: bool,
    ) -> (ActiveUp, Vec<u8>) {
        let tid = self.alloc_tid();
        let dest = self
            .batches
            .get(&job.batch)
            .map_or(Dest::Save, |batch| batch.dest);
        let meta = wire::Meta {
            name: job.name.clone(),
            size: job.size,
            mime: job.mime.clone(),
            mtime_ms: job.mtime_ms,
            purpose: dest.purpose().to_owned(),
            batch_id: job.batch.clone(),
            batch_index: job.index as u64,
            batch_count: self.batch_size(&job.batch),
            drop: dest.point(),
        };
        self.shared
            .update(job.row, |row| row.state = FileState::Connecting);
        let offer = wire::encode_json(wire::OFFER, tid, &meta.to_json());
        let active = ActiveUp {
            job,
            tid,
            pipelined,
            accepted: false,
            finishing: false,
            done_at: None,
            file: None,
            seq: 0,
            sent: 0,
            acked: 0,
            hasher: Some(hasher),
        };
        (active, offer)
    }

    /// Every file of a drop is offered before any content goes out, as the web viewer does: the
    /// PC starts the drop once it holds the whole set, and answers each offer then.
    pub(super) async fn start_drop_batch(&mut self, id: &str) {
        let (jobs, keep): (Vec<UpJob>, Vec<UpJob>) = std::mem::take(&mut self.ups)
            .into_iter()
            .partition(|job| job.batch == id);
        self.ups = keep.into();
        let hashers: Result<Vec<Sha256>, _> = jobs.iter().map(|_| Sha256::new()).collect();
        let Ok(hashers) = hashers else {
            for job in &jobs {
                self.shared.fail(job.row, "unreadable");
            }
            self.cancel_on_pc(id);
            self.batches.remove(id);
            return;
        };
        let mut offers = Vec::new();
        for (job, hasher) in jobs.into_iter().zip(hashers) {
            let (active, offer) = self.active_for(job, hasher, true);
            self.offered.push_back(active);
            offers.push(offer);
        }
        self.accepts_due = offers.len();
        self.up = self.offered.pop_front();
        for offer in offers {
            self.send_bytes(offer).await;
        }
    }

    /// A packet for a drop file that is not the one sending: an ACCEPT of its offer, the PC's
    /// ACK of a DONE, its RESULT, or the end of the whole drop.
    pub(super) async fn on_queued_packet(&mut self, packet: wire::Packet) {
        let tid = packet.transfer_id;
        let waiting = self.offered.iter().any(|a| a.tid == tid);
        match packet.kind {
            wire::ACCEPT if waiting => self.offer_accepted().await,
            wire::ACK if !waiting => {}
            wire::RESULT if !waiting => match wire::parse_result(&packet.payload) {
                Some((true, _)) => {
                    if let Some(at) = self.settling.iter().position(|a| a.tid == tid) {
                        let done = self.settling.remove(at);
                        self.finish_row(done.job.row, true, None);
                        self.retire_batch(&done.job.batch);
                    }
                    self.pump().await;
                }
                Some((false, error)) => {
                    let code = error.unwrap_or_else(|| "refused".to_owned());
                    self.fail_drop_file(tid, &code).await;
                }
                None => self.fail_drop_file(tid, "unexpected").await,
            },
            wire::CANCEL => {
                let reason = wire::parse_cancel(&packet.payload);
                self.fail_drop_file(tid, reason.as_deref().unwrap_or("refused"))
                    .await;
            }
            _ => self.fail_drop_file(tid, "unexpected").await,
        }
    }

    /// The PC could not take a drop at its spot: the same files are sent to its Downloads
    /// instead, so they arrive and are never lost. The failed rows keep the reason.
    pub(super) fn save_instead(&mut self, batch: &str, code: &str) {
        let lost = code.starts_with("drop-")
            && !matches!(code, "drop-cancelled" | "drop-too-large")
            || code == "invalid-drop";
        if !lost
            || !self
                .batches
                .get(batch)
                .is_some_and(|b| b.dest.point().is_some())
        {
            return;
        }
        let jobs = self
            .up
            .iter()
            .chain(self.offered.iter())
            .chain(self.settling.iter())
            .map(|active| &active.job)
            .chain(self.ups.iter());
        // The card of the drop follows these rows, so it can say they were saved.
        let tracked = self.shared.lock().drop_rows.clone();
        let mut seeds: Vec<Seed> = Vec::new();
        let mut saved: Vec<u64> = Vec::new();
        for job in jobs.filter(|job| job.batch == batch) {
            let row = self.shared.add_row(
                FileDirection::Up,
                job.name.clone(),
                job.size,
                FilePurpose::Save,
            );
            if tracked.contains(&job.row) {
                saved.push(row);
            }
            seeds.push(Seed {
                row,
                path: job.path.clone(),
                name: job.name.clone(),
                size: job.size,
                mtime_ms: job.mtime_ms,
            });
        }
        self.shared.lock().drop_saved.extend(saved);
        if !seeds.is_empty() {
            self.start_hashing(seeds, Dest::Save);
        }
    }

    pub(super) fn save_up_instead(&mut self, code: &str) {
        if let Some(batch) = self.up.as_ref().map(|active| active.job.batch.clone()) {
            self.save_instead(&batch, code);
        }
    }

    /// One file of a drop failed: the drop is one piece, so every file of it fails with it.
    pub(super) async fn fail_drop_file(&mut self, tid: u32, code: &str) {
        let batch = self
            .offered
            .iter()
            .chain(self.settling.iter())
            .find(|a| a.tid == tid)
            .map(|a| a.job.batch.clone());
        if let Some(batch) = batch {
            self.save_instead(&batch, code);
        }
        let item = if let Some(at) = self.offered.iter().position(|a| a.tid == tid) {
            self.offered.remove(at)
        } else {
            self.settling
                .iter()
                .position(|a| a.tid == tid)
                .map(|at| self.settling.remove(at))
        };
        let Some(item) = item else { return };
        self.finish_row(item.job.row, false, Some(code));
        if self
            .up
            .as_ref()
            .is_some_and(|a| a.job.batch == item.job.batch)
        {
            self.abort_upload(code).await;
        } else {
            self.abandon_batch(&item.job.batch, "cancelled");
            self.pump().await;
        }
    }

    /// A drop the PC has held for more than [`WAITING_DROP`] without an answer (Explorer asking
    /// whether to replace a file) ends when something else is queued behind it: the PC is told,
    /// the old rows say why, and the new work goes ahead. Returns true when something ended.
    pub(super) async fn supersede_waiting_drop(&mut self, now: Instant) -> bool {
        if self.ups.is_empty() {
            return false;
        }
        let mut stale: Vec<String> = Vec::new();
        for active in self.up.iter().chain(self.settling.iter()) {
            let waited = active.finishing
                && active
                    .done_at
                    .is_some_and(|at| now.saturating_duration_since(at) >= WAITING_DROP);
            let drop = self
                .batches
                .get(&active.job.batch)
                .is_some_and(|b| b.dest.point().is_some());
            if waited && drop && !stale.contains(&active.job.batch) {
                stale.push(active.job.batch.clone());
            }
        }
        for batch in &stale {
            let held: Vec<(u32, u64)> = self
                .up
                .iter()
                .chain(self.offered.iter())
                .chain(self.settling.iter())
                .filter(|a| &a.job.batch == batch)
                .map(|a| (a.tid, a.job.row))
                .collect();
            for (tid, row) in held {
                let cancel =
                    wire::encode_json(wire::CANCEL, tid, &wire::cancel_json("drop-superseded"));
                self.send_bytes(cancel).await;
                self.finish_row(row, false, Some("drop-superseded"));
            }
            if self.up.as_ref().is_some_and(|a| &a.job.batch == batch) {
                self.finish_up(false, Some("drop-superseded"));
            }
            self.abandon_batch(batch, "cancelled");
        }
        !stale.is_empty()
    }

    /// The batch has nothing left to send or await: forget it.
    pub(super) fn retire_batch(&mut self, id: &str) {
        let open = self.ups.iter().any(|job| job.batch == id)
            || self.offered.iter().any(|a| a.job.batch == id)
            || self.settling.iter().any(|a| a.job.batch == id)
            || self.up.as_ref().is_some_and(|a| a.job.batch == id);
        if !open {
            self.batches.remove(id);
        }
    }

    /// A drop file's DONE is out: it waits for the drop's end while the next file sends.
    pub(super) fn settle_and_promote(&mut self) -> Result<bool, &'static str> {
        if !self.up.as_ref().is_some_and(|active| active.pipelined) {
            return Ok(false);
        }
        let Some(done) = self.up.take() else {
            return Ok(false);
        };
        self.settling.push(done);
        let Some(mut next) = self.offered.pop_front() else {
            return Ok(false);
        };
        let opened = File::open(&next.job.path);
        let row = next.job.row;
        match opened {
            Ok(file) => {
                next.accepted = true;
                next.file = Some(file);
                self.up = Some(next);
                self.shared.update(row, |row| row.state = FileState::Active);
                Ok(true)
            }
            Err(_) => {
                self.up = Some(next);
                Err("unreadable")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::batch::{Announce, Batch};
    use super::super::dest::DropPoint;
    use super::*;

    fn engine_with_drop(count: usize) -> Engine {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut engine = Engine::new(Default::default(), tx);
        let dest = Dest::Drop(DropPoint {
            x: 10,
            y: 20,
            generation: 1,
            viewport_revision: 1,
        });
        let files = (0..count)
            .map(|index| wire::Announced {
                name: format!("f{index}.txt"),
                size: 4,
                mime: String::new(),
                mtime_ms: 0,
                sha256: [0; 32],
            })
            .collect();
        engine.batches.insert(
            "b".into(),
            Batch {
                files,
                dest,
                announce: Announce::Acked,
                deadline: None,
                retry_at: None,
                retried: false,
                cancel_sent: false,
            },
        );
        for index in 0..count {
            let path =
                std::env::temp_dir().join(format!("bp-drop-test-{}-{index}", std::process::id()));
            std::fs::write(&path, b"data").unwrap();
            engine.ups.push_back(UpJob {
                row: index as u64 + 1,
                path,
                name: format!("f{index}.txt"),
                size: 4,
                mime: String::new(),
                mtime_ms: 0,
                sha256: [0; 32],
                batch: "b".into(),
                index,
            });
        }
        engine
    }

    fn packet(kind: u8, transfer_id: u32, payload: &[u8]) -> wire::Packet {
        wire::Packet {
            kind,
            transfer_id,
            seq: 0,
            payload: payload.to_vec(),
        }
    }

    fn run<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn a_drop_offers_every_file_and_sends_content_only_after_all_are_accepted() {
        // The PC starts the drop once it holds the whole set; content sent before that is lost.
        run(async {
            let mut engine = engine_with_drop(3);
            engine.next_upload().await;
            assert!(engine.ups.is_empty(), "all three offers go out at once");
            assert_eq!(engine.offered.len(), 2);
            let tids: Vec<u32> = std::iter::once(engine.up.as_ref().unwrap().tid)
                .chain(engine.offered.iter().map(|active| active.tid))
                .collect();
            for tid in &tids[..2] {
                engine
                    .on_upload_packet(packet(wire::ACCEPT, *tid, &[]))
                    .await;
                assert!(
                    !engine.up.as_ref().unwrap().accepted,
                    "content waits for the last ACCEPT"
                );
            }
            engine
                .on_upload_packet(packet(wire::ACCEPT, tids[2], &[]))
                .await;
            // The last ACCEPT opens the gate (the test has no socket, so the content itself
            // cannot go out).
            assert_eq!(engine.accepts_due, 0);
        });
    }

    #[test]
    fn a_drop_the_pc_cannot_take_is_sent_to_its_downloads_instead() {
        run(async {
            let mut engine = engine_with_drop(3);
            // The rows of the drop, which the card follows.
            engine.shared.lock().drop_rows = vec![1, 2, 3];
            engine.next_upload().await;
            let first = engine.up.as_ref().unwrap().tid;
            engine
                .on_upload_packet(packet(
                    wire::CANCEL,
                    first,
                    b"{\"reason\":\"drop-unavailable\"}",
                ))
                .await;
            assert_eq!(
                engine.shared.rows().len(),
                3,
                "a Downloads row for each file of the drop"
            );
            let saved = engine.shared.lock().drop_saved.clone();
            assert_eq!(saved.len(), 3, "the card follows the Downloads rows");
            assert!(engine.shared.rows().iter().all(|row| saved.contains(&row.id)));
            // What the user stopped, or what is too large for any spot, is not sent anywhere.
            let mut engine = engine_with_drop(2);
            engine.next_upload().await;
            let first = engine.up.as_ref().unwrap().tid;
            engine
                .on_upload_packet(packet(
                    wire::CANCEL,
                    first,
                    b"{\"reason\":\"drop-cancelled\"}",
                ))
                .await;
            assert!(engine.shared.rows().is_empty());
        });
    }

    #[test]
    fn one_cancelled_file_ends_the_whole_drop_instead_of_leaving_part_of_it() {
        run(async {
            let mut engine = engine_with_drop(3);
            engine.next_upload().await;
            let queued = engine.offered[1].tid;
            engine
                .on_upload_packet(packet(
                    wire::CANCEL,
                    queued,
                    b"{\"reason\":\"drop-timeout\"}",
                ))
                .await;
            assert!(engine.up.is_none() && engine.offered.is_empty() && engine.settling.is_empty());
            assert!(engine.batches.is_empty());
        });
    }

    #[test]
    fn a_pc_that_stops_answering_ends_every_row_of_the_drop_with_an_error() {
        run(async {
            let mut engine = engine_with_drop(3);
            for job in engine.ups.iter_mut() {
                job.row = engine.shared.add_row(
                    FileDirection::Up,
                    job.name.clone(),
                    job.size,
                    FilePurpose::Drop,
                );
            }
            engine.next_upload().await;
            engine.host_went_silent();
            let rows = engine.shared.rows();
            assert_eq!(rows.len(), 3);
            assert!(rows
                .iter()
                .all(|row| row.error.as_deref() == Some("timeout")));
            assert!(engine.up.is_none() && engine.offered.is_empty() && engine.settling.is_empty());
            assert!(engine.batches.is_empty());
        });
    }

    #[test]
    fn a_new_upload_ends_a_drop_the_pc_has_held_unanswered_and_says_why() {
        run(async {
            let mut engine = engine_with_drop(1);
            let row =
                engine
                    .shared
                    .add_row(FileDirection::Up, "f0.txt".into(), 4, FilePurpose::Drop);
            engine.ups[0].row = row;
            engine.next_upload().await;
            let mut next = engine_with_drop(1).ups.pop_front().unwrap();
            next.batch = "next".into();
            engine.ups.push_back(next);
            {
                let active = engine.up.as_mut().unwrap();
                active.finishing = true;
                active.done_at = Some(Instant::now());
            }
            // The PC is still within its first seconds: a normal drop is left alone.
            assert!(!engine.supersede_waiting_drop(Instant::now()).await);
            assert!(engine.up.is_some());
            // Explorer has been asking its question for a while: the new work ends the old drop.
            let later = Instant::now() + WAITING_DROP;
            assert!(engine.supersede_waiting_drop(later).await);
            assert!(engine.up.is_none());
            assert_eq!(engine.ups.len(), 1, "the new upload stays queued");
            assert_eq!(
                engine.shared.rows()[0].error.as_deref(),
                Some("drop-superseded")
            );
        });
    }
}
