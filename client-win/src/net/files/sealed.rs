//! Relay end-to-end sealing of file chunks, viewer side (docs/architecture/relay-e2ee.md, "File
//! chunks").
//!
//! Every cryptographic step is a call into `bp_device_key::phase2`; this module decides what a
//! sealed transfer's OFFER carries, builds each transfer's sealer or opener from its ids, and
//! names the failed check. The mode is a property of the transfer: a transfer that starts with a
//! [`FileSeal`] is sealed to its end, and one without it stays plain.

use bp_device_key::phase2::{E2eDirection, E2eError, FileOpener, FileSealer, SALT_LEN};
use rand::rngs::OsRng;
use rand::TryRngCore;

use crate::net::media_e2e::FileSeal;

use super::wire;

/// What DONE carries on a sealed transfer; the sealed announcement has the real hash.
pub(super) const SEALED_DONE: [u8; 32] = [0; 32];

/// The OFFER of a sealed transfer: placeholders, and only the batch ids a relay needs to route.
/// The PC takes everything else from the sealed `file-batch`.
pub(super) fn placeholder(meta: &wire::Meta) -> wire::Meta {
    wire::Meta {
        name: "file".to_owned(),
        size: 0,
        mime: String::new(),
        mtime_ms: 0,
        purpose: wire::PURPOSE_SAVE.to_owned(),
        batch_id: meta.batch_id.clone(),
        batch_index: meta.batch_index,
        batch_count: meta.batch_count,
        drop: None,
    }
}

/// Whether the file socket's OFFER of a sealed download is the placeholder of this offer.
pub(super) fn is_placeholder(meta: &wire::Meta, offer_id: &str) -> bool {
    meta.batch_id == offer_id
        && meta.name == "file"
        && meta.size == 0
        && meta.mime.is_empty()
        && meta.mtime_ms == 0
        && meta.purpose == wire::PURPOSE_SAVE
        && meta.drop.is_none()
}

/// The first 16 bytes of a packet: the associated data of its chunk.
fn header(kind: u8, transfer_id: u32, seq: u32) -> [u8; wire::HEADER] {
    let mut out = [0u8; wire::HEADER];
    out.copy_from_slice(&wire::encode(kind, transfer_id, seq, &[]));
    out
}

/// Seals the chunks of one upload.
pub(super) struct UpSeal {
    sealer: FileSealer,
}

impl UpSeal {
    /// A sealer with a fresh OS-random salt for file `index` of `batch`.
    pub(super) fn new(
        seal: &FileSeal,
        batch: &str,
        index: u64,
        size: u64,
    ) -> Result<Self, E2eError> {
        let mut salt = [0u8; SALT_LEN];
        OsRng.try_fill_bytes(&mut salt).map_err(|_| E2eError::Internal)?;
        Self::with_salt(seal, batch, index, size, salt)
    }

    pub(super) fn with_salt(
        seal: &FileSeal,
        batch: &str,
        index: u64,
        size: u64,
        salt: [u8; SALT_LEN],
    ) -> Result<Self, E2eError> {
        let sealer = FileSealer::new(&seal.keys, E2eDirection::ViewerToPc, batch, index, size, salt)?;
        Ok(Self { sealer })
    }

    /// How many DATA packets the file has (at least one).
    pub(super) fn chunk_count(&self) -> u64 {
        self.sealer.chunk_count()
    }

    /// The DATA packet for chunk `seq`, holding `bytes` of the file.
    pub(super) fn data(&mut self, tid: u32, seq: u32, bytes: &[u8]) -> Result<Vec<u8>, E2eError> {
        let sealed = self.sealer.seal_chunk(header(wire::DATA, tid, seq), bytes)?;
        Ok(wire::encode(wire::DATA, tid, seq, &sealed))
    }
}

/// How an upload's chunks go out, fixed when its OFFER is made.
pub(super) enum Sealing {
    Plain,
    Sealed(Box<UpSeal>),
    /// The sealer could not be made (the check is named): the transfer ends, nothing goes plain.
    Broken(&'static str),
}

impl Sealing {
    /// The sealing of upload file `index` of `batch` when the session's files are sealed.
    pub(super) fn start(seal: Option<&FileSeal>, batch: &str, index: u64, size: u64) -> Self {
        match seal {
            None => Self::Plain,
            Some(seal) => match UpSeal::new(seal, batch, index, size) {
                Ok(sealer) => Self::Sealed(Box::new(sealer)),
                Err(error) => Self::Broken(check(error)),
            },
        }
    }
}

/// Opens the chunks of one download.
pub(super) struct DownSeal {
    seal: FileSeal,
    opener: FileOpener,
}

impl DownSeal {
    /// An opener for item `item` of offer `offer`, whose sealed size is `size`.
    pub(super) fn new(seal: &FileSeal, offer: &str, item: u32, size: u64) -> Result<Self, E2eError> {
        let opener = FileOpener::new(&seal.keys, E2eDirection::PcToViewer, offer, u64::from(item), size)?;
        Ok(Self {
            seal: seal.clone(),
            opener,
        })
    }

    /// The file bytes of DATA chunk `seq`. Any failure ends this transfer.
    pub(super) fn open(&mut self, tid: u32, seq: u32, payload: &[u8]) -> Result<Vec<u8>, E2eError> {
        let head = header(wire::DATA, tid, seq);
        let opener = &mut self.opener;
        self.seal
            .with_seen(|seen| opener.open_chunk(head, payload, seen))
    }

    /// DONE: every chunk has to have arrived.
    pub(super) fn finish(&self) -> Result<(), E2eError> {
        self.opener.finish()
    }
}

/// The error text of a refused transfer: the check that failed, never content.
pub(super) fn check(error: E2eError) -> &'static str {
    error.log_name()
}

#[cfg(test)]
#[path = "sealed_tests.rs"]
mod tests;
