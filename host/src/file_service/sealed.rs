//! Relay end-to-end sealing of file chunks, PC side (`docs/architecture/relay-e2ee.md`, "File
//! chunks").
//!
//! Every cryptographic step is a call into `bp_device_key::phase2`. This module decides which mode
//! a transfer is in, what its OFFER carries (placeholders; the real name, size, type, time,
//! purpose and drop point come from the viewer's sealed `file-batch`), builds the transfer's
//! sealer or opener, and names the check that failed. The mode is a property of the transfer: it
//! is taken from the session's caps when the transfer starts and never changes.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use bp_device_key::phase2::{
    E2eDirection, E2eError, E2eKeys, FileOpener, FileSealer, SeenSalts, FILE_CHUNK, SALT_LEN,
};
use rand_core::{OsRng, RngCore};
use tracing::warn;

use super::confirm::{Confirm, Key, Verdict};
use super::{lock, OfferedFile, Receiving, Shared};
use crate::dk_host::MediaWire;
use crate::file_control::SealedResult;
use crate::file_transfer::{
    self as ft, Body, OfferMeta, Packet, Purpose, TransferError, SHA256_BYTES,
};

/// The keys of one handshake's file channel and the salts seen on it.
#[derive(Clone)]
pub(super) struct FileKeys {
    keys: Arc<E2eKeys>,
    /// Salts seen on this handshake's file channels, whichever socket carried them.
    pub(super) seen: Arc<Mutex<SeenSalts>>,
    /// The sealed results the viewer's downloads wait for, kept as long as the keys.
    results: Arc<Mutex<Confirm>>,
}

/// How file transfers go over the socket for the current viewer.
#[derive(Clone)]
pub(super) enum Wire {
    /// The viewer's `caps` has not arrived: no transfer may start.
    NotReady,
    /// Not both sides list `file-aead-v1`: today's plain BPF1 packets.
    Plain,
    /// Both sides list it: every chunk is sealed.
    Sealed(FileKeys),
}

impl Wire {
    /// Takes over what the session says now. The salts seen stay while the same keys are in use.
    pub(super) fn follow(&mut self, next: MediaWire) {
        *self = match (next, &*self) {
            (MediaWire::NotReady, _) => Self::NotReady,
            (MediaWire::Plain, _) => Self::Plain,
            (MediaWire::Sealed(keys), Self::Sealed(current))
                if Arc::ptr_eq(&keys, &current.keys) =>
            {
                Self::Sealed(current.clone())
            }
            (MediaWire::Sealed(keys), _) => Self::Sealed(FileKeys {
                keys,
                seen: Arc::new(Mutex::new(SeenSalts::new())),
                results: Arc::new(Mutex::new(Confirm::default())),
            }),
        };
    }
}

/// The OFFER of a sealed transfer: placeholders and the ids a relay needs to route.
pub(super) fn placeholder(meta: &OfferMeta) -> OfferMeta {
    OfferMeta {
        name: "file".to_owned(),
        size: 0,
        mime: String::new(),
        mtime_ms: 0,
        purpose: Purpose::Save,
        batch_id: meta.batch_id.clone(),
        batch_index: meta.batch_index,
        batch_count: meta.batch_count,
        drop: None,
    }
}

fn is_placeholder(meta: &OfferMeta) -> bool {
    meta.name == "file"
        && meta.size == 0
        && meta.mime.is_empty()
        && meta.mtime_ms == 0
        && meta.purpose == Purpose::Save
        && meta.drop.is_none()
}

/// A refusal: logged with the check that failed, never with content.
fn refused(check: &'static str, transfer: u32) -> &'static str {
    warn!(transfer, check, "sealed file transfer refused");
    check
}

/// What an OFFER on the file socket means. In a sealed session it has to be the placeholder, and
/// the real values are the announced ones; a plain session takes the OFFER as it is. `Err` is the
/// reason for the refusal.
pub(super) fn resolve_offer(
    shared: &Mutex<Shared>,
    id: u32,
    meta: OfferMeta,
) -> Result<(OfferMeta, Option<FileKeys>), &'static str> {
    let state = lock(shared);
    match state.wire.clone() {
        Wire::NotReady => Err(refused("not-ready", id)),
        Wire::Plain => Ok((meta, None)),
        Wire::Sealed(keys) => {
            if !is_placeholder(&meta) {
                return Err(refused(E2eError::Plain.log_name(), id));
            }
            let real = state
                .auth
                .announced_offer(
                    &meta.batch_id,
                    meta.batch_index,
                    meta.batch_count,
                    Instant::now(),
                )
                .ok_or_else(|| refused("unannounced", id))?;
            Ok((real, Some(keys)))
        }
    }
}

/// The mode a download starts in.
pub(super) fn download_mode(shared: &Mutex<Shared>) -> Result<Option<FileKeys>, &'static str> {
    match lock(shared).wire.clone() {
        Wire::NotReady => Err("not-ready"),
        Wire::Plain => Ok(None),
        Wire::Sealed(keys) => Ok(Some(keys)),
    }
}

/// Opens the chunks of one upload.
pub(super) struct Open {
    keys: FileKeys,
    opener: FileOpener,
    /// The bytes the last chunk took on the wire beyond its file bytes.
    overhead: u64,
}

impl Open {
    pub(super) fn new(keys: &FileKeys, meta: &OfferMeta) -> Result<Self, E2eError> {
        let opener = FileOpener::new(
            &keys.keys,
            E2eDirection::ViewerToPc,
            &meta.batch_id,
            u64::from(meta.batch_index),
            meta.size,
        )?;
        Ok(Self {
            keys: keys.clone(),
            opener,
            overhead: 0,
        })
    }

    /// The file bytes of the DATA packet `packet` (header and payload). Any failure ends the
    /// transfer and is named by its check.
    pub(super) fn chunk(&mut self, id: u32, packet: &[u8]) -> Result<Vec<u8>, &'static str> {
        let (head, payload) = packet.split_at(ft::HEADER_BYTES);
        let head: [u8; ft::HEADER_BYTES] = head.try_into().map_err(|_| "e2ee-input")?;
        let mut seen = self
            .keys
            .seen
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let plain = self
            .opener
            .open_chunk(head, payload, &mut seen)
            .map_err(|error| refused(error.log_name(), id))?;
        self.overhead = (payload.len() - plain.len()) as u64;
        Ok(plain)
    }

    /// The bytes the last opened chunk took beyond its file bytes: what the ACK counts on top.
    pub(super) fn overhead(&self) -> u64 {
        self.overhead
    }
}

/// The sealed side of an upload's OFFER: an opener when the OFFER was sealed, none when plain.
pub(super) fn open_for(
    keys: Option<&FileKeys>,
    meta: &OfferMeta,
) -> Result<Option<Open>, &'static str> {
    keys.map(|keys| Open::new(keys, meta))
        .transpose()
        .map_err(|error| error.log_name())
}

/// What DONE of a sealed transfer has to be, and the hash to hold the bytes to. Plain: DONE's
/// hash is the sender's claim and goes on to be compared. Sealed: DONE carries zeros, every
/// chunk has to have arrived, and the bytes are held to the announced hash.
pub(super) fn done_hash(
    open: Option<&Open>,
    id: u32,
    done: &[u8; SHA256_BYTES],
    announced: &[u8; SHA256_BYTES],
) -> Result<[u8; SHA256_BYTES], &'static str> {
    let Some(open) = open else {
        return Ok(*done);
    };
    if *done != [0; SHA256_BYTES] {
        return Err(refused(E2eError::Plain.log_name(), id));
    }
    open.opener
        .finish()
        .map_err(|error| refused(error.log_name(), id))?;
    Ok(*announced)
}

/// Seals the chunks of one download.
pub(super) struct Seal {
    sealer: FileSealer,
    chunks: u64,
}

impl Seal {
    /// A sealer with a fresh OS-random salt for item `item` of offer `offer`.
    pub(super) fn new(
        keys: &FileKeys,
        offer: &str,
        item: u32,
        size: u64,
    ) -> Result<Self, E2eError> {
        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);
        let sealer = FileSealer::new(
            &keys.keys,
            E2eDirection::PcToViewer,
            offer,
            u64::from(item),
            size,
            salt,
        )?;
        let chunks = sealer.chunk_count();
        Ok(Self { sealer, chunks })
    }

    /// Every DATA packet has been sent: a file has at least one chunk, even an empty one.
    pub(super) fn complete(&self, seq: u32) -> bool {
        u64::from(seq) >= self.chunks
    }

    /// The payload size of chunk `seq` on the wire (every chunk is padded to full size).
    pub(super) fn wire_len(seq: u32) -> usize {
        FILE_CHUNK + 16 + if seq == 0 { SALT_LEN } else { 0 }
    }

    /// The payload of DATA chunk `seq` holding `bytes` of the file.
    pub(super) fn chunk(
        &mut self,
        id: u32,
        seq: u32,
        bytes: &[u8],
    ) -> Result<Vec<u8>, &'static str> {
        let packet = ft::encode(&Packet {
            transfer_id: id,
            seq,
            body: Body::Data(&[0]),
        });
        let head: [u8; ft::HEADER_BYTES] = packet[..ft::HEADER_BYTES]
            .try_into()
            .map_err(|_| "e2ee-input")?;
        self.sealer
            .seal_chunk(head, bytes)
            .map_err(|error| refused(error.log_name(), id))
    }
}

/// DONE of an upload: the sender's hash (plain) or the sealed rules, and then the bytes against
/// the hash they are held to.
pub(super) fn verdict(
    receiving: &Receiving,
    id: u32,
    done: &[u8; SHA256_BYTES],
    actual: &[u8; SHA256_BYTES],
) -> Result<(), &'static str> {
    let expected = done_hash(receiving.open.as_ref(), id, done, &receiving.announced)?;
    if expected != receiving.announced {
        return Err(TransferError::HashMismatch.code());
    }
    receiving
        .state
        .on_done(&expected, actual)
        .map_err(TransferError::code)
}

/// The mode of a download and its sealer.
pub(super) fn start_download(
    shared: &Mutex<Shared>,
    offer: &str,
    item: &OfferedFile,
) -> Result<Option<Seal>, &'static str> {
    download_mode(shared)?
        .map(|keys| Seal::new(&keys, offer, item.id, item.size))
        .transpose()
        .map_err(|error| error.log_name())
}

/// The DONE hash of a download: zeros when sealed (the viewer holds the sealed hash).
pub(super) fn done_for(seal: Option<&Seal>, hash: [u8; SHA256_BYTES]) -> [u8; SHA256_BYTES] {
    if seal.is_some() {
        [0; SHA256_BYTES]
    } else {
        hash
    }
}

/// The file bytes of the next DATA packet and its payload size on the wire.
pub(super) fn lens(seal: Option<&Seal>, seq: u32, remaining: u64) -> (usize, usize) {
    let max = if seal.is_some() {
        FILE_CHUNK
    } else {
        ft::MAX_DATA_BYTES
    };
    let len = remaining.min(max as u64) as usize;
    (
        len,
        if seal.is_some() {
            Seal::wire_len(seq)
        } else {
            len
        },
    )
}

// --- the sealed file-result ------------------------------------------------------------------

/// Tells the viewer, over the sealed control channel, that an upload passed its final check
/// (`error` is `None`) or failed it. Only in a sealed session; the clear RESULT follows.
pub(super) fn tell_result(shared: &Mutex<Shared>, meta: &OfferMeta, error: Option<&str>) {
    let mut state = lock(shared);
    if matches!(state.wire, Wire::Sealed(_)) {
        let message =
            crate::file_control::file_result_message(&meta.batch_id, meta.batch_index, error);
        state.outbox.signals.push(message);
    }
}

/// Runs `f` on the confirmations of this session's file channel; `None` when it is not sealed.
fn with_results<T>(shared: &Mutex<Shared>, f: impl FnOnce(&mut Confirm) -> T) -> Option<T> {
    let state = lock(shared);
    let Wire::Sealed(keys) = &state.wire else {
        return None;
    };
    let mut results = keys.results.lock().unwrap_or_else(|p| p.into_inner());
    Some(f(&mut results))
}

/// A sealed download starts: its sealed result will be needed.
pub(super) fn begin_download(shared: &Mutex<Shared>, key: Option<&Key>) {
    if let Some(key) = key {
        with_results(shared, |results| results.begin(key.clone()));
    }
}

/// A sealed download ended without needing a sealed result.
pub(super) fn end_download(shared: &Mutex<Shared>, key: Option<&Key>) {
    if let Some(key) = key {
        with_results(shared, |results| results.end(key));
    }
}

/// What the clear RESULT of a download means. Sealed, a clear `ok` is only a hint: the verdict
/// is the sealed one, here already or `None` while the 30 seconds run; a clear failure ends it.
pub(super) fn settle_download(
    shared: &Mutex<Shared>,
    key: Option<&Key>,
    clear: Verdict,
    now: Instant,
) -> Option<Verdict> {
    match (key, clear) {
        (Some(key), Ok(())) => {
            with_results(shared, |results| results.wait_for(key.clone(), now)).flatten()
        }
        (Some(key), Err(code)) => {
            end_download(shared, Some(key));
            Some(Err(code))
        }
        (None, clear) => Some(clear),
    }
}

/// The file socket closed. A sealed download whose DONE went out waits for its sealed result;
/// any other one ends.
pub(super) fn socket_closed(shared: &Mutex<Shared>, key: Option<&Key>, done: bool) {
    let Some(key) = key else { return };
    if !done {
        return end_download(shared, Some(key));
    }
    let now = Instant::now();
    if let Some(Some(verdict)) = with_results(shared, |results| results.wait_for(key.clone(), now))
    {
        record_download(shared, &verdict, None);
    }
}

/// A viewer's sealed `file-result` arrived. It ends the download waiting for it; one for a
/// download still under way is kept for its clear RESULT; an unmatched or duplicate one is ignored.
pub(super) fn result_arrived(shared: &Mutex<Shared>, result: SealedResult) {
    let key = (result.id, result.index);
    let verdict = with_results(shared, |results| results.arrive(key, result.verdict)).flatten();
    match verdict {
        Some(verdict) => record_download(shared, &verdict, None),
        None => tracing::debug!("sealed file-result kept or ignored"),
    }
}

/// Downloads that got no sealed result within 30 seconds end as failed, logged `e2ee-result`.
pub(super) fn expire(shared: &Mutex<Shared>, now: Instant) {
    let count = with_results(shared, |results| results.expired(now)).unwrap_or(0);
    if count > 0 {
        warn!(count, check = "e2ee-result", "download not confirmed");
        lock(shared).stats.downloads_failed += count as u64;
    }
}

/// Counts a download the viewer's verdict ended: delivered, or failed with the viewer's code.
/// `detail` (transfer id, name, size, start) is there when the clear RESULT is at hand.
pub(super) fn record_download(
    shared: &Mutex<Shared>,
    verdict: &Verdict,
    detail: Option<(u32, &str, u64, Instant)>,
) {
    let mut state = lock(shared);
    match verdict {
        Ok(()) => {
            state.stats.downloads_ok += 1;
            if let Some((transfer, name, bytes, started)) = detail {
                let elapsed = started.elapsed().as_secs_f64().max(0.001);
                tracing::info!(
                    transfer,
                    name,
                    bytes,
                    ms = (elapsed * 1000.0) as u64,
                    mbps = format!("{:.1}", bytes as f64 * 8.0 / elapsed / 1e6),
                    "file download delivered"
                );
            } else {
                tracing::info!("file download delivered (sealed result)");
            }
        }
        Err(code) => {
            state.stats.downloads_failed += 1;
            warn!(error = code.as_str(), "file download failed on the client");
        }
    }
}
