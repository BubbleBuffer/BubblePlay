//! File chunks: a file cut into fixed-size sealed chunks, the last one padded with zeros.

use std::fmt;

use aes_gcm::Aes256Gcm;
use zeroize::Zeroizing;

use super::{
    aead_open, aead_seal, cipher_for, file_stream_key, E2eChannel, E2eDirection, E2eError,
    E2eKeys, SeenSalts, SALT_LEN, TAG_LEN,
};

/// The plaintext bytes of every chunk. With the 16-byte tag, and the 32-byte salt in front of
/// chunk 0, a DATA payload is at most 65,536 bytes.
pub const FILE_CHUNK: usize = 65_488;
/// The BPF1 header that is the associated data of every chunk.
pub const FILE_HEADER_LEN: usize = 16;

/// The most chunks a file can have: the chunk number is a u32 in the header.
const MAX_CHUNKS: u64 = 1 << 32;

/// The number of chunks of a file of `size` bytes: at least one.
fn count_for(size: u64) -> Result<u64, E2eError> {
    let count = size.div_ceil(FILE_CHUNK as u64).max(1);
    if count > MAX_CHUNKS {
        return Err(E2eError::Invalid);
    }
    Ok(count)
}

/// The chunk number in a BPF1 header (u32 little-endian at byte 12).
fn header_seq(header: &[u8; FILE_HEADER_LEN]) -> u64 {
    let mut bytes = [0u8; 4];
    bytes.copy_from_slice(&header[12..]);
    u64::from(u32::from_le_bytes(bytes))
}

/// The real (unpadded) bytes of chunk `seq` in a file of `size` bytes.
fn real_len(size: u64, seq: u64) -> usize {
    let rest = size.saturating_sub(seq * FILE_CHUNK as u64);
    rest.min(FILE_CHUNK as u64) as usize
}

/// The sending side of one file transfer.
pub struct FileSealer {
    cipher: Aes256Gcm,
    salt: [u8; SALT_LEN],
    size: u64,
    count: u64,
    next: u64,
}

impl FileSealer {
    /// A sealer for one announced file with the sender's fresh random `salt`. `direction` is
    /// the direction the bytes travel; `batch_id` and `index` name the file.
    pub fn new(
        keys: &E2eKeys,
        direction: E2eDirection,
        batch_id: &str,
        index: u64,
        size: u64,
        salt: [u8; SALT_LEN],
    ) -> Result<Self, E2eError> {
        let count = count_for(size)?;
        let root = keys.root(E2eChannel::File, direction);
        let key = file_stream_key(root, &salt, batch_id, index)?;
        Ok(Self {
            cipher: cipher_for(&key),
            salt,
            size,
            count,
            next: 0,
        })
    }

    /// The number of DATA chunks the file has.
    pub fn chunk_count(&self) -> u64 {
        self.count
    }

    /// Seals the next chunk. `header` is its 16-byte BPF1 header, whose chunk number must be
    /// the next one in order; `data` is the chunk's real bytes (the last chunk is padded here).
    /// The payload of chunk 0 starts with the salt.
    pub fn seal_chunk(
        &mut self,
        header: [u8; FILE_HEADER_LEN],
        data: &[u8],
    ) -> Result<Vec<u8>, E2eError> {
        if self.next >= self.count || header_seq(&header) != self.next {
            return Err(E2eError::Counter);
        }
        if data.len() != real_len(self.size, self.next) {
            return Err(E2eError::Invalid);
        }
        let mut padded = Zeroizing::new(vec![0u8; FILE_CHUNK]);
        padded[..data.len()].copy_from_slice(data);
        let sealed = aead_seal(&self.cipher, self.next, &header, &padded)?;
        let payload = if self.next == 0 {
            let mut first = Vec::with_capacity(SALT_LEN + sealed.len());
            first.extend_from_slice(&self.salt);
            first.extend_from_slice(&sealed);
            first
        } else {
            sealed
        };
        self.next += 1;
        Ok(payload)
    }
}

impl fmt::Debug for FileSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSealer")
            .field("next", &self.next)
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

/// The receiving side of one file transfer. It accepts the chunks in order and no more than the
/// announced size needs. Any failure ends it: every later call fails with [`E2eError::Closed`].
pub struct FileOpener {
    root: Zeroizing<[u8; 32]>,
    batch_id: String,
    index: u64,
    size: u64,
    count: u64,
    cipher: Option<Aes256Gcm>,
    next: u64,
    dead: bool,
}

impl FileOpener {
    /// An opener for one announced file. `direction` is the direction the bytes travel; `size`
    /// is the size from the sealed announcement.
    pub fn new(
        keys: &E2eKeys,
        direction: E2eDirection,
        batch_id: &str,
        index: u64,
        size: u64,
    ) -> Result<Self, E2eError> {
        Ok(Self {
            root: Zeroizing::new(*keys.root(E2eChannel::File, direction)),
            batch_id: batch_id.to_owned(),
            index,
            size,
            count: count_for(size)?,
            cipher: None,
            next: 0,
            dead: false,
        })
    }

    /// The number of DATA chunks the file has.
    pub fn chunk_count(&self) -> u64 {
        self.count
    }

    /// Opens the next chunk and returns its real bytes (the last chunk is cut to the size). The
    /// salt is read from chunk 0 and admitted to `seen` once chunk 0 authenticates.
    pub fn open_chunk(
        &mut self,
        header: [u8; FILE_HEADER_LEN],
        payload: &[u8],
        seen: &mut SeenSalts,
    ) -> Result<Vec<u8>, E2eError> {
        if self.dead {
            return Err(E2eError::Closed);
        }
        let result = self.open_inner(&header, payload, seen);
        if result.is_err() {
            self.dead = true;
        }
        result
    }

    /// Checks that exactly [`FileOpener::chunk_count`] chunks were opened: a DONE before the
    /// last chunk, or a socket that closed early, fails here.
    pub fn finish(&self) -> Result<(), E2eError> {
        if self.dead {
            return Err(E2eError::Closed);
        }
        if self.next == self.count {
            Ok(())
        } else {
            Err(E2eError::Incomplete)
        }
    }

    fn open_inner(
        &mut self,
        header: &[u8; FILE_HEADER_LEN],
        payload: &[u8],
        seen: &mut SeenSalts,
    ) -> Result<Vec<u8>, E2eError> {
        let seq = header_seq(header);
        if seq != self.next || seq >= self.count {
            return Err(E2eError::Counter);
        }
        let mut fresh_salt = None;
        let body = if seq == 0 {
            if payload.len() != SALT_LEN + FILE_CHUNK + TAG_LEN {
                return Err(E2eError::Open);
            }
            let (head, body) = payload.split_at(SALT_LEN);
            let mut salt = [0u8; SALT_LEN];
            salt.copy_from_slice(head);
            if seen.contains(&salt) {
                return Err(E2eError::Salt);
            }
            let key = file_stream_key(&self.root, &salt, &self.batch_id, self.index)?;
            self.cipher = Some(cipher_for(&key));
            fresh_salt = Some(salt);
            body
        } else if payload.len() == FILE_CHUNK + TAG_LEN {
            payload
        } else {
            return Err(E2eError::Open);
        };
        let cipher = self.cipher.as_ref().ok_or(E2eError::Internal)?;
        let mut plaintext = aead_open(cipher, seq, header, body)?;
        if let Some(salt) = fresh_salt {
            seen.admit(&salt)?;
        }
        plaintext.truncate(real_len(self.size, seq));
        self.next += 1;
        Ok(plaintext)
    }
}

impl fmt::Debug for FileOpener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileOpener")
            .field("next", &self.next)
            .field("count", &self.count)
            .field("dead", &self.dead)
            .finish_non_exhaustive()
    }
}
