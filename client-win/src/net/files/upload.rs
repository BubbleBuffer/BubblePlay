//! Sending files to the PC. Every file is hashed first, the batch is announced on the sealed
//! control channel (`file-batch`) and the transfer only starts once the PC acknowledges it. The
//! file then goes out in 64 KiB chunks inside a 1 MiB window of un-ACKed bytes, ends with the
//! SHA-256 and waits for the PC's RESULT.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::model::files::FileState;

use super::batch::{Announce, Batch};
use super::dest::Dest;
use super::engine::Engine;
use super::hash::Sha256;
use super::{wire, Cmd, Seed};

/// A file ready to send: its hash is known and announced.
pub(crate) struct UpJob {
    pub row: u64,
    pub path: std::path::PathBuf,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub mtime_ms: u64,
    pub sha256: [u8; 32],
    pub batch: String,
    pub index: usize,
}

/// What the hashing thread found out about a pick.
pub(crate) struct Prepared {
    batch: String,
    dest: Dest,
    jobs: Vec<UpJob>,
    failed: Vec<(u64, &'static str)>,
}

pub(super) struct ActiveUp {
    pub job: UpJob,
    pub tid: u32,
    /// Part of a drop batch: offered with its siblings, sent one after the other.
    pub(super) pipelined: bool,
    pub(super) accepted: bool,
    pub(super) finishing: bool,
    /// When the last byte and DONE went out: the PC has been answering since.
    pub(super) done_at: Option<std::time::Instant>,
    pub(super) file: Option<File>,
    pub(super) seq: u32,
    pub(super) sent: u64,
    pub(super) acked: u64,
    pub(super) hasher: Option<Sha256>,
}

/// What to do next with the running upload.
enum Step {
    Stop,
    Send(Vec<u8>),
    Last(Vec<u8>),
    Abort(&'static str),
}

/// The name sent to the PC: the file's own name, no control characters, within the wire limit.
pub(super) fn upload_name(path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let mut name: String = raw
        .unwrap_or_default()
        .chars()
        .filter(|ch| !ch.is_control())
        .collect();
    while name.len() > 1024 {
        name.pop();
    }
    if name.trim().is_empty() {
        "file".to_owned()
    } else {
        name
    }
}

pub(super) fn modified_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_millis() as u64)
}

fn hash_file(path: &Path, size: u64) -> Result<[u8; 32], &'static str> {
    let mut file = File::open(path).map_err(|_| "unreadable")?;
    let mut hasher = Sha256::new().map_err(|_| "unreadable")?;
    let mut buffer = vec![0u8; wire::MAX_CHUNK];
    let mut total = 0u64;
    loop {
        let read = file.read(&mut buffer).map_err(|_| "unreadable")?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if !hasher.update(&buffer[..read]) {
            return Err("unreadable");
        }
    }
    if total != size {
        return Err("size-mismatch");
    }
    hasher.finish().ok_or("unreadable")
}

fn prepare(seeds: Vec<Seed>, dest: Dest) -> Prepared {
    let batch = wire::hex(&rand::random::<[u8; 16]>());
    let mut jobs = Vec::new();
    let mut failed = Vec::new();
    for seed in seeds {
        match hash_file(&seed.path, seed.size) {
            Ok(sha256) => jobs.push(UpJob {
                row: seed.row,
                path: seed.path,
                name: seed.name,
                size: seed.size,
                mime: String::new(),
                mtime_ms: seed.mtime_ms,
                sha256,
                batch: batch.clone(),
                index: 0,
            }),
            Err(code) => failed.push((seed.row, code)),
        }
    }
    Prepared {
        batch,
        dest,
        jobs,
        failed,
    }
}

/// Read until the buffer is full or the file ends; the number of bytes read.
fn read_full(file: &mut File, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        let read = file.read(&mut buffer[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}

impl Engine {
    /// Hash the picked files on their own thread, so pings and a running download go on.
    pub(super) fn start_hashing(&self, seeds: Vec<Seed>, dest: Dest) {
        let tx = self.tx.clone();
        let started = std::thread::Builder::new()
            .name("bp-files-hash".into())
            .spawn(move || drop(tx.send(Cmd::Prepared(prepare(seeds, dest)))));
        drop(started);
    }

    pub(super) async fn on_prepared(&mut self, prepared: Prepared) {
        for (row, code) in &prepared.failed {
            self.shared.fail(*row, code);
        }
        let mut jobs: Vec<UpJob> = prepared
            .jobs
            .into_iter()
            .filter(|job| {
                !self
                    .shared
                    .state_of(job.row)
                    .is_none_or(FileState::finished)
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        for (index, job) in jobs.iter_mut().enumerate() {
            job.index = index;
        }
        let files = jobs
            .iter()
            .map(|job| wire::Announced {
                name: job.name.clone(),
                size: job.size,
                mime: job.mime.clone(),
                mtime_ms: job.mtime_ms,
                sha256: job.sha256,
            })
            .collect();
        self.batches.insert(
            prepared.batch,
            Batch {
                files,
                dest: prepared.dest,
                announce: Announce::New,
                deadline: None,
                retry_at: None,
                retried: false,
                cancel_sent: false,
            },
        );
        self.ups.extend(jobs);
        self.pump().await;
    }

    /// Start the next upload once the PC admitted its batch (announcing it first).
    pub(super) async fn next_upload(&mut self) {
        if !self.offered.is_empty() || !self.settling.is_empty() {
            return;
        }
        let Some(batch_id) = self.ups.front().map(|job| job.batch.clone()) else {
            return;
        };
        if !self.admitted(&batch_id) {
            return;
        }
        let drop = self
            .batches
            .get(&batch_id)
            .is_some_and(|b| b.dest.point().is_some());
        if drop && self.batch_size(&batch_id) > 1 {
            return self.start_drop_batch(&batch_id).await;
        }
        if let Some(job) = self.ups.pop_front() {
            self.start_upload(job).await;
        }
    }

    async fn start_upload(&mut self, job: UpJob) {
        let Ok(hasher) = Sha256::new() else {
            self.shared.fail(job.row, "unreadable");
            self.finish_batch_item(&job.batch, false);
            return;
        };
        let (active, offer) = self.active_for(job, hasher, false);
        self.up = Some(active);
        self.accepts_due = 1;
        self.send_bytes(offer).await;
    }

    pub(super) fn batch_size(&self, id: &str) -> u64 {
        self.batches
            .get(id)
            .map_or(1, |batch| batch.files.len() as u64)
    }

    pub(super) async fn on_upload_packet(&mut self, packet: wire::Packet) {
        self.touch();
        if self
            .up
            .as_ref()
            .is_none_or(|active| active.tid != packet.transfer_id)
        {
            return self.on_queued_packet(packet).await;
        }
        match packet.kind {
            wire::ACCEPT => self.offer_accepted().await,
            wire::ACK => self.upload_acked(wire::ack_total(&packet)).await,
            wire::RESULT => match wire::parse_result(&packet.payload) {
                Some((true, _)) if self.up.as_ref().is_some_and(|a| !a.finishing) => {
                    self.abort_upload("unexpected").await;
                }
                Some((ok, error)) => {
                    if !ok {
                        self.save_up_instead(error.as_deref().unwrap_or("refused"));
                    }
                    self.finish_up(ok, Some(error.as_deref().unwrap_or("refused")));
                    self.pump().await;
                }
                None => self.abort_upload("unexpected").await,
            },
            wire::CANCEL => {
                let reason = wire::parse_cancel(&packet.payload);
                self.save_up_instead(reason.as_deref().unwrap_or("refused"));
                self.finish_up(false, Some(reason.as_deref().unwrap_or("refused")));
                self.pump().await;
            }
            _ => self.abort_upload("unexpected").await,
        }
    }

    /// An ACCEPT: data starts once every offer of the batch has been accepted.
    pub(super) async fn offer_accepted(&mut self) {
        self.accepts_due = self.accepts_due.saturating_sub(1);
        if self.accepts_due == 0 {
            self.upload_accepted().await;
        }
    }

    async fn upload_accepted(&mut self) {
        let Some(active) = self.up.as_mut() else {
            return;
        };
        if active.accepted {
            return self.abort_upload("unexpected").await;
        }
        match File::open(&active.job.path) {
            Ok(file) => {
                active.accepted = true;
                active.file = Some(file);
                let row = active.job.row;
                self.shared.update(row, |row| row.state = FileState::Active);
                self.pump_upload().await;
            }
            Err(_) => self.abort_upload("unreadable").await,
        }
    }

    async fn upload_acked(&mut self, total: u64) {
        let Some(active) = self.up.as_mut() else {
            return;
        };
        if !active.accepted || total < active.acked || total > active.sent {
            return self.abort_upload("unexpected").await;
        }
        active.acked = total;
        let row = active.job.row;
        self.shared.update(row, |row| row.bytes = total);
        self.pump_upload().await;
    }

    /// Send chunks while the window has room, then DONE with the file's SHA-256.
    async fn pump_upload(&mut self) {
        loop {
            match self.next_chunk() {
                Step::Stop => return,
                Step::Abort(code) => return self.abort_upload(code).await,
                Step::Send(bytes) => {
                    if !self.send_bytes(bytes).await {
                        return;
                    }
                }
                Step::Last(bytes) => {
                    self.send_bytes(bytes).await;
                    match self.settle_and_promote() {
                        Ok(true) => {}
                        Ok(false) => return,
                        Err(code) => return self.abort_upload(code).await,
                    }
                }
            }
        }
    }

    fn next_chunk(&mut self) -> Step {
        let Some(active) = self.up.as_mut() else {
            return Step::Stop;
        };
        if !active.accepted || active.finishing {
            return Step::Stop;
        }
        let room = wire::WINDOW.saturating_sub(active.sent - active.acked);
        let remaining = active.job.size - active.sent;
        if room < wire::MAX_CHUNK as u64 && room < remaining {
            return Step::Stop;
        }
        let want = remaining.min(wire::MAX_CHUNK as u64) as usize;
        let mut buffer = vec![0u8; want.max(1)];
        let Some(file) = active.file.as_mut() else {
            return Step::Abort("unreadable");
        };
        let read = match read_full(file, &mut buffer) {
            Ok(read) => read,
            Err(_) => return Step::Abort("unreadable"),
        };
        // At the end one more byte is asked for: a file that grew is not the file announced.
        if (want == 0 && read > 0) || (want > 0 && read < want) {
            return Step::Abort("size-mismatch");
        }
        if want == 0 {
            let digest = active.hasher.take().and_then(Sha256::finish);
            let Some(digest) = digest else {
                return Step::Abort("unreadable");
            };
            active.finishing = true;
            active.done_at = Some(std::time::Instant::now());
            let (tid, row) = (active.tid, active.job.row);
            self.shared
                .update(row, |row| row.state = FileState::Verifying);
            return Step::Last(wire::encode(wire::DONE, tid, 0, &digest));
        }
        if !active
            .hasher
            .as_mut()
            .is_some_and(|hasher| hasher.update(&buffer[..read]))
        {
            return Step::Abort("unreadable");
        }
        let packet = wire::encode(wire::DATA, active.tid, active.seq, &buffer[..read]);
        active.seq += 1;
        active.sent += read as u64;
        Step::Send(packet)
    }

    /// Stop the running upload: tell the PC, then record why.
    pub(super) async fn abort_upload(&mut self, code: &str) {
        if let Some(tid) = self.up.as_ref().map(|active| active.tid) {
            let cancel = wire::encode_json(wire::CANCEL, tid, &wire::cancel_json(code));
            self.send_bytes(cancel).await;
        }
        self.finish_up(false, Some(code));
        self.pump().await;
    }

    pub(super) fn finish_up(&mut self, ok: bool, error: Option<&str>) {
        let Some(active) = self.up.take() else {
            return;
        };
        self.finish_row(active.job.row, ok, error);
        self.finish_batch_item(&active.job.batch, ok);
    }

    /// Record how a row ended: done, cancelled or failed with the protocol's code.
    pub(super) fn finish_row(&self, row: u64, ok: bool, error: Option<&str>) {
        self.shared.update(row, |row| {
            if row.state.finished() {
                return;
            }
            match (ok, error) {
                (true, _) => {
                    row.state = FileState::Done;
                    row.bytes = row.size;
                }
                (false, Some("cancelled")) => row.state = FileState::Cancelled,
                (false, other) => {
                    row.state = FileState::Failed;
                    row.error = Some(other.unwrap_or("unexpected").to_owned());
                }
            }
        });
    }

    /// One file of a batch is over; a failed or cancelled one takes the rest of the batch with it.
    fn finish_batch_item(&mut self, id: &str, ok: bool) {
        if !ok {
            self.abandon_batch(id, "cancelled");
        } else {
            self.retire_batch(id);
        }
    }

    pub(super) async fn cancel_upload(&mut self, row: u64) {
        if self.up.as_ref().is_some_and(|active| active.job.row == row) {
            return self.abort_upload("cancelled").await;
        }
        let queued = self
            .offered
            .iter()
            .chain(self.settling.iter())
            .find(|a| a.job.row == row)
            .map(|a| a.tid);
        if let Some(tid) = queued {
            return self.fail_drop_file(tid, "cancelled").await;
        }
        if let Some(at) = self.ups.iter().position(|job| job.row == row) {
            if let Some(job) = self.ups.remove(at) {
                self.finish_row(row, false, Some("cancelled"));
                self.finish_batch_item(&job.batch, false);
            }
        }
    }

    /// The socket is gone or never came: what ran stops, queued work fails with `code`.
    pub(super) fn fail_active(&mut self, code: &str) {
        // The files waiting behind the running one end with the same code: ending the running
        // one first would take them down as "cancelled".
        let queued: Vec<ActiveUp> = self
            .offered
            .drain(..)
            .chain(self.settling.drain(..))
            .collect();
        for item in queued {
            self.finish_row(item.job.row, false, Some(code));
            self.batches.remove(&item.job.batch);
        }
        self.finish_up(false, Some(code));
        self.finish_down(false, Some(code));
    }

    pub(super) fn fail_queued(&mut self, code: &str) {
        let active = self.up.as_ref().map(|active| active.job.batch.clone());
        let held: Vec<String> = self.settling.iter().map(|a| a.job.batch.clone()).collect();
        for job in std::mem::take(&mut self.ups) {
            self.shared.fail(job.row, code);
        }
        let ids: Vec<String> = self.batches.keys().cloned().collect();
        for id in ids {
            if active.as_deref() != Some(id.as_str()) && !held.contains(&id) {
                self.cancel_on_pc(&id);
                self.batches.remove(&id);
            }
        }
        for job in std::mem::take(&mut self.downs) {
            self.shared.fail(job.row, code);
        }
    }
}
