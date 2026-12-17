//! Receiving files from the PC. The PC offers files on the sealed channel (`file-offer`, with
//! each file's name, size and SHA-256); Download asks for them one at a time (`file-request`,
//! then REQUEST on the file socket). The bytes are written to a temporary file in
//! `Downloads\BubblePlay`, checked against the sealed size and hash, and only then given their
//! name there (never over an existing file). A failed or cancelled download leaves nothing.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::model::files::FileState;

use super::confirm;
use super::engine::Engine;
use super::hash::Sha256;
use super::names::{collision_name, sanitize_file_name};
use super::sealed::{self, DownSeal};
use super::wire;

/// The REQUEST packet goes out this long after the sealed `file-request`, so the host has seen
/// that one first.
const REQUEST_DELAY: Duration = Duration::from_millis(50);

pub(super) struct DownJob {
    pub row: u64,
    pub offer_id: String,
    pub item: wire::Item,
}

/// The file being written: a temporary name until it is complete.
struct Target {
    file: File,
    temp: PathBuf,
    dir: PathBuf,
    name: String,
}

pub(super) struct ActiveDown {
    pub tid: u32,
    job: DownJob,
    /// REQUEST, waiting for its turn after the sealed `file-request`.
    request: Option<(Vec<u8>, Instant)>,
    target: Option<Target>,
    offered: bool,
    received: u64,
    /// DATA payload bytes received: what ACK counts (sealed chunks are longer than their bytes).
    wire: u64,
    /// Present when the transfer is sealed end to end.
    sealed: Option<DownSeal>,
    next_seq: u32,
    last_acked: u64,
    pending_since: Option<Instant>,
    hasher: Option<Sha256>,
}

#[cfg(windows)]
fn known_downloads() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let raw = unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) }.ok()?;
    let text = unsafe { raw.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(raw.0 as *const std::ffi::c_void)) };
    text.map(PathBuf::from)
}

#[cfg(not(windows))]
fn known_downloads() -> Option<PathBuf> {
    None
}

#[cfg(test)]
thread_local! {
    /// A test's own folder in place of `Downloads\BubblePlay`.
    pub(super) static TEST_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// `Downloads\BubblePlay`, the only place a download is written.
fn downloads_dir() -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = TEST_DIR.with(|dir| dir.borrow().clone()) {
        return dir;
    }
    let base = known_downloads().unwrap_or_else(|| {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
        PathBuf::from(home.unwrap_or_default()).join("Downloads")
    });
    base.join("BubblePlay")
}

/// Mark the saved file as coming from the internet zone, like a browser download (best effort:
/// a file system without alternate streams just has no mark).
fn mark_of_the_web(path: &std::path::Path) {
    if cfg!(windows) {
        let stream = format!("{}:Zone.Identifier", path.display());
        drop(std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n"));
    }
}

impl Target {
    fn create(name: String) -> io::Result<Self> {
        let dir = downloads_dir();
        std::fs::create_dir_all(&dir)?;
        for _ in 0..16 {
            let temp = dir.join(format!("{name}.{:08x}.part", rand::random::<u32>()));
            match OpenOptions::new().write(true).create_new(true).open(&temp) {
                Ok(file) => {
                    return Ok(Self {
                        file,
                        temp,
                        dir,
                        name,
                    })
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    /// Give the finished file its name: the first of "name", "name (1)", "name (2)"... that is
    /// free. The complete temporary file is linked under the name, which fails if the name is
    /// taken, so nothing is overwritten and no empty or partial file ever stands under the final
    /// name. A folder without hard links claims the name with an empty file for the rename
    /// instead, and removes the claim on every failure.
    fn publish(self) -> io::Result<PathBuf> {
        let Self {
            file,
            temp,
            dir,
            name,
        } = self;
        drop(file);
        let result = Self::name_it(&temp, &dir, &name);
        drop(std::fs::remove_file(&temp));
        result
    }

    fn name_it(temp: &Path, dir: &Path, name: &str) -> io::Result<PathBuf> {
        for n in 0..1000 {
            let candidate = dir.join(if n == 0 {
                name.to_owned()
            } else {
                collision_name(name, n)
            });
            match std::fs::hard_link(temp, &candidate) {
                Ok(()) => {
                    mark_of_the_web(&candidate);
                    return Ok(candidate);
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(_) => match Self::claim_and_rename(temp, &candidate) {
                    Ok(true) => {
                        mark_of_the_web(&candidate);
                        return Ok(candidate);
                    }
                    Ok(false) => continue,
                    Err(error) => return Err(error),
                },
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    /// `Ok(false)` when the name is taken. The claim is gone again if the rename fails.
    fn claim_and_rename(temp: &Path, candidate: &Path) -> io::Result<bool> {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(candidate)
        {
            Ok(claim) => {
                drop(claim);
                if let Err(error) = std::fs::rename(temp, candidate) {
                    drop(std::fs::remove_file(candidate));
                    return Err(error);
                }
                Ok(true)
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn discard(self) {
        let Self { file, temp, .. } = self;
        drop(file);
        drop(std::fs::remove_file(temp));
    }
}

impl Engine {
    pub(super) async fn start_download(&mut self, job: DownJob) {
        let Ok(hasher) = Sha256::new() else {
            self.shared.fail(job.row, "save-failed");
            return;
        };
        let sealed = match self.seal.as_ref() {
            None => None,
            Some(seal) => match DownSeal::new(seal, &job.offer_id, job.item.id, job.item.size) {
                Ok(open) => Some(open),
                Err(error) => return self.shared.fail(job.row, sealed::check(error)),
            },
        };
        self.shared
            .push_outbound(wire::request_message(&job.offer_id, &[job.item.id]));
        let tid = self.alloc_tid();
        let request = wire::encode_json(
            wire::REQUEST,
            tid,
            &wire::request_json(&job.offer_id, job.item.id),
        );
        self.shared
            .update(job.row, |row| row.state = FileState::Connecting);
        self.down = Some(ActiveDown {
            tid,
            job,
            request: Some((request, Instant::now() + REQUEST_DELAY)),
            target: None,
            offered: false,
            received: 0,
            wire: 0,
            sealed,
            next_seq: 0,
            last_acked: 0,
            pending_since: None,
            hasher: Some(hasher),
        });
    }

    /// Timers of the running download: the delayed REQUEST, and an ACK that waited 100 ms.
    pub(super) async fn ack_if_due(&mut self, now: Instant) {
        let Some(active) = self.down.as_mut() else {
            return;
        };
        if active.request.as_ref().is_some_and(|(_, at)| now >= *at)
            && !self.shared.outbound_pending()
        {
            if let Some((request, _)) = active.request.take() {
                self.send_bytes(request).await;
            }
            return;
        }
        let due = active
            .pending_since
            .is_some_and(|since| now.duration_since(since) >= Duration::from_millis(wire::ACK_MS));
        if due && active.wire > active.last_acked {
            self.send_ack().await;
        }
    }

    async fn send_ack(&mut self) {
        let Some(active) = self.down.as_mut() else {
            return;
        };
        active.last_acked = active.wire;
        active.pending_since = None;
        let packet = wire::ack(active.tid, active.wire);
        self.send_bytes(packet).await;
    }

    pub(super) async fn on_download_packet(&mut self, packet: wire::Packet) {
        self.touch();
        match packet.kind {
            wire::OFFER => self.download_offer(&packet.payload).await,
            wire::DATA => self.download_data(packet.seq, &packet.payload).await,
            wire::DONE => self.download_done(&packet.payload).await,
            wire::CANCEL => {
                let reason = wire::parse_cancel(&packet.payload);
                self.finish_down(false, Some(reason.as_deref().unwrap_or("refused")));
                self.pump().await;
            }
            _ => self.abort_download("unexpected").await,
        }
    }

    /// The file socket's OFFER: it has to agree with the sealed offer on size and offer id.
    /// The saved name and size come from the sealed offer, never from the file socket.
    async fn download_offer(&mut self, payload: &[u8]) {
        let Some(active) = self.down.as_mut() else {
            return;
        };
        // Sealed: the OFFER is a placeholder; name and size come from the sealed offer.
        let sealed = active.sealed.is_some();
        let agrees = wire::parse_meta(payload).is_some_and(|meta| {
            if sealed {
                sealed::is_placeholder(&meta, &active.job.offer_id)
            } else {
                wire::matches_offer(&active.job.item, &active.job.offer_id, &meta)
            }
        });
        if active.offered || !agrees {
            return self.abort_download("unexpected").await;
        }
        let name = sanitize_file_name(&active.job.item.name);
        match Target::create(name) {
            Ok(target) => {
                active.target = Some(target);
                active.offered = true;
                active.request = None;
                let (row, tid) = (active.job.row, active.tid);
                self.shared.update(row, |row| row.state = FileState::Active);
                self.send_bytes(wire::encode(wire::ACCEPT, tid, 0, &[]))
                    .await;
            }
            Err(_) => self.abort_download("save-failed").await,
        }
    }

    async fn download_data(&mut self, seq: u32, chunk: &[u8]) {
        let Some(active) = self.down.as_mut() else {
            return;
        };
        let size = active.job.item.size;
        let tid = active.tid;
        let wire_len = chunk.len() as u64;
        let opened = if !active.offered || seq != active.next_seq {
            Err("seq-gap")
        } else if let Some(open) = active.sealed.as_mut() {
            open.open(tid, seq, chunk).map_err(sealed::check)
        } else {
            Ok(chunk.to_vec())
        };
        let chunk = match opened {
            Ok(bytes) if active.received + bytes.len() as u64 <= size => bytes,
            Ok(_) => return self.abort_download("size-mismatch").await,
            Err(code) => return self.abort_download(code).await,
        };
        let chunk = chunk.as_slice();
        let written = active
            .target
            .as_mut()
            .is_some_and(|t| t.file.write_all(chunk).is_ok());
        let hashed = active
            .hasher
            .as_mut()
            .is_some_and(|hasher| hasher.update(chunk));
        if !written || !hashed {
            return self.abort_download("save-failed").await;
        }
        active.received += chunk.len() as u64;
        active.wire += wire_len;
        active.next_seq += 1;
        if active.wire - active.last_acked > wire::WINDOW {
            return self.abort_download("window-exceeded").await;
        }
        let now = Instant::now();
        let since = *active.pending_since.get_or_insert(now);
        let (row, received) = (active.job.row, active.received);
        let due = active.wire - active.last_acked >= wire::ACK_BYTES
            || now.duration_since(since) >= Duration::from_millis(wire::ACK_MS);
        self.shared.update(row, |row| row.bytes = received);
        if due {
            self.send_ack().await;
        }
    }

    async fn download_done(&mut self, digest: &[u8]) {
        let Some(active) = self.down.as_ref() else {
            return;
        };
        if !active.offered || active.received != active.job.item.size {
            return self.fail_download("size-mismatch").await;
        }
        let row = active.job.row;
        self.shared
            .update(row, |row| row.state = FileState::Verifying);
        if let Some(error) = active.sealed.as_ref().and_then(|open| open.finish().err()) {
            return self.fail_download(sealed::check(error)).await;
        }
        if self.down.as_ref().is_some_and(|a| a.wire > a.last_acked) {
            self.send_ack().await;
        }
        let Some(active) = self.down.as_mut() else {
            return;
        };
        let actual = active.hasher.take().and_then(Sha256::finish);
        let sealed_hash = &active.job.item.sha256;
        // Sealed: DONE carries zeros and only the sealed hash counts; plain: DONE's hash is a
        // cross-check.
        let is_sealed = active.sealed.is_some();
        let done_ok = if is_sealed {
            digest == sealed::SEALED_DONE.as_slice()
        } else {
            actual.is_some_and(|actual| actual[..] == *digest)
        };
        if !(done_ok && actual.is_some_and(|actual| wire::hex(&actual) == *sealed_hash)) {
            return self.fail_download("hash-mismatch").await;
        }
        let published = active.target.take().map(Target::publish);
        match published {
            Some(Ok(_)) => {
                let tid = active.tid;
                if active.sealed.is_some() {
                    confirm::tell_download_result(&self.shared, &active.job, None);
                }
                self.send_bytes(wire::encode_json(
                    wire::RESULT,
                    tid,
                    &wire::result_json(true, None),
                ))
                .await;
                self.finish_down(true, None);
                self.pump().await;
            }
            _ => self.fail_download("save-failed").await,
        }
    }

    /// The PC is told why (RESULT), then the download ends and nothing is kept.
    async fn fail_download(&mut self, code: &str) {
        if let Some(tid) = self.down.as_ref().map(|active| active.tid) {
            if let Some(active) = self.down.as_ref().filter(|a| a.sealed.is_some()) {
                confirm::tell_download_result(&self.shared, &active.job, Some(code));
            }
            let result = wire::result_json(false, Some(code));
            self.send_bytes(wire::encode_json(wire::RESULT, tid, &result))
                .await;
        }
        self.finish_down(false, Some(code));
        self.pump().await;
    }

    /// Stop the running download: tell the PC, then record why.
    pub(super) async fn abort_download(&mut self, code: &str) {
        if let Some(tid) = self.down.as_ref().map(|active| active.tid) {
            let cancel = wire::encode_json(wire::CANCEL, tid, &wire::cancel_json(code));
            self.send_bytes(cancel).await;
        }
        self.finish_down(false, Some(code));
        self.pump().await;
    }

    pub(super) fn finish_down(&mut self, ok: bool, error: Option<&str>) {
        let Some(mut active) = self.down.take() else {
            return;
        };
        if let Some(target) = active.target.take() {
            target.discard();
        }
        self.finish_row(active.job.row, ok, error);
    }

    pub(super) async fn cancel_download(&mut self, row: u64) {
        if self
            .down
            .as_ref()
            .is_some_and(|active| active.job.row == row)
        {
            return self.abort_download("cancelled").await;
        }
        if let Some(at) = self.downs.iter().position(|job| job.row == row) {
            drop(self.downs.remove(at));
            self.finish_row(row, false, Some("cancelled"));
        }
    }
}

#[cfg(test)]
#[path = "download_tests.rs"]
mod tests;
