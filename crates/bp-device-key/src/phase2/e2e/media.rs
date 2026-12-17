//! Media records: the open record, then sealed video and audio messages with their own keys and
//! counters.

use std::fmt;

use aes_gcm::Aes256Gcm;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use super::{
    aead_open, aead_seal, cipher_for, media_open_key, media_stream_key, E2eChannel, E2eDirection,
    E2eError, E2eKeys, SeenSalts, SALT_LEN, TAG_LEN,
};
use crate::phase2::MAX_CTL_SEQ;

/// The clear prefix of every media record: `BPE1`, type u8, three zero bytes, counter u64 BE.
pub const MEDIA_PREFIX_LEN: usize = 16;
/// The tag of the open record: HMAC-SHA256 over the prefix and the salt.
pub const MEDIA_OPEN_TAG_LEN: usize = 32;
/// The open record: a prefix with counter 0, the 32-byte salt, then the 32-byte tag.
pub const MEDIA_OPEN_LEN: usize = MEDIA_PREFIX_LEN + SALT_LEN + MEDIA_OPEN_TAG_LEN;
/// The bytes the open tag covers: the prefix and the salt.
const OPEN_SIGNED_LEN: usize = MEDIA_PREFIX_LEN + SALT_LEN;

const MAGIC: &[u8] = b"BPE1";
const TYPE_OPEN: u8 = 0;
const TYPE_VIDEO: u8 = 1;
const TYPE_AUDIO: u8 = 2;

/// The two kinds of sealed media message. Each has its own key and counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    /// A BPV4 message (type 1).
    Video,
    /// A BPA1 message (type 2).
    Audio,
}

impl MediaKind {
    const fn type_byte(self) -> u8 {
        match self {
            Self::Video => TYPE_VIDEO,
            Self::Audio => TYPE_AUDIO,
        }
    }

    const fn channel(self) -> E2eChannel {
        match self {
            Self::Video => E2eChannel::Video,
            Self::Audio => E2eChannel::Audio,
        }
    }
}

fn prefix(type_byte: u8, counter: u64) -> [u8; MEDIA_PREFIX_LEN] {
    let mut out = [0u8; MEDIA_PREFIX_LEN];
    out[..4].copy_from_slice(MAGIC);
    out[4] = type_byte;
    out[8..].copy_from_slice(&counter.to_be_bytes());
    out
}

/// One kind's key and its counter: the next one to seal, or the only one to accept.
struct Lane {
    cipher: Aes256Gcm,
    counter: u64,
}

impl Lane {
    fn new(keys: &E2eKeys, kind: MediaKind, salt: &[u8; SALT_LEN]) -> Result<Self, E2eError> {
        let root = keys.root(kind.channel(), E2eDirection::PcToViewer);
        let key = media_stream_key(root, salt)?;
        Ok(Self {
            cipher: cipher_for(&key),
            counter: 0,
        })
    }
}

/// The sending side of one media socket (the PC). Video and audio have separate counters.
pub struct MediaSealer {
    video: Lane,
    audio: Lane,
}

impl MediaSealer {
    /// A sealer for a new media socket with the sender's fresh random `salt`, and the open
    /// record that must be the first binary message on the socket.
    pub fn new(
        keys: &E2eKeys,
        salt: [u8; SALT_LEN],
    ) -> Result<(Self, [u8; MEDIA_OPEN_LEN]), E2eError> {
        let sealer = Self {
            video: Lane::new(keys, MediaKind::Video, &salt)?,
            audio: Lane::new(keys, MediaKind::Audio, &salt)?,
        };
        let mut open = [0u8; MEDIA_OPEN_LEN];
        open[..MEDIA_PREFIX_LEN].copy_from_slice(&prefix(TYPE_OPEN, 0));
        open[MEDIA_PREFIX_LEN..OPEN_SIGNED_LEN].copy_from_slice(&salt);
        let tag = open_mac(keys, &open[..OPEN_SIGNED_LEN])?
            .finalize()
            .into_bytes();
        open[OPEN_SIGNED_LEN..].copy_from_slice(&tag);
        Ok((sealer, open))
    }

    /// Seals one BPV4 or BPA1 message. Call it right before the socket write so counters have
    /// no gaps. The counter stops at [`MAX_CTL_SEQ`].
    pub fn seal(&mut self, kind: MediaKind, message: &[u8]) -> Result<Vec<u8>, E2eError> {
        let lane = match kind {
            MediaKind::Video => &mut self.video,
            MediaKind::Audio => &mut self.audio,
        };
        if lane.counter > MAX_CTL_SEQ {
            return Err(E2eError::Counter);
        }
        let head = prefix(kind.type_byte(), lane.counter);
        let sealed = aead_seal(&lane.cipher, lane.counter, &head, message)?;
        lane.counter += 1;
        let mut out = Vec::with_capacity(MEDIA_PREFIX_LEN + sealed.len());
        out.extend_from_slice(&head);
        out.extend_from_slice(&sealed);
        Ok(out)
    }
}

impl fmt::Debug for MediaSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaSealer")
            .field("video", &self.video.counter)
            .field("audio", &self.audio.counter)
            .finish_non_exhaustive()
    }
}

/// The receiving side of one media socket (the viewer). It accepts a record only when it is the
/// exact next counter of its kind and opens under the socket's key. Any failure ends the
/// opener: the caller closes the socket, and every later call fails with [`E2eError::Closed`].
pub struct MediaOpener {
    video: Lane,
    audio: Lane,
    dead: bool,
}

impl MediaOpener {
    /// Starts a socket from its first binary message, which must be the open record with a salt
    /// that `seen` has not admitted before.
    pub fn open_socket(
        keys: &E2eKeys,
        first_record: &[u8],
        seen: &mut SeenSalts,
    ) -> Result<Self, E2eError> {
        let salt = parse_open(keys, first_record)?;
        let video = Lane::new(keys, MediaKind::Video, &salt)?;
        let audio = Lane::new(keys, MediaKind::Audio, &salt)?;
        seen.admit(&salt)?;
        Ok(Self {
            video,
            audio,
            dead: false,
        })
    }

    /// Opens one sealed record and returns its kind and the BPV4 or BPA1 message.
    pub fn open(&mut self, record: &[u8]) -> Result<(MediaKind, Vec<u8>), E2eError> {
        if self.dead {
            return Err(E2eError::Closed);
        }
        let result = self.open_inner(record);
        if result.is_err() {
            self.dead = true;
        }
        result
    }

    fn open_inner(&mut self, record: &[u8]) -> Result<(MediaKind, Vec<u8>), E2eError> {
        check_magic(record)?;
        if record.len() < MEDIA_PREFIX_LEN + TAG_LEN {
            return Err(E2eError::Open);
        }
        let (head, body) = record.split_at(MEDIA_PREFIX_LEN);
        if head[5..8] != [0; 3] {
            return Err(E2eError::Open);
        }
        // Type 0 (a second open record) and every unknown type land here.
        let kind = match head[4] {
            TYPE_VIDEO => MediaKind::Video,
            TYPE_AUDIO => MediaKind::Audio,
            _ => return Err(E2eError::Open),
        };
        let lane = match kind {
            MediaKind::Video => &mut self.video,
            MediaKind::Audio => &mut self.audio,
        };
        if counter_of(head) != lane.counter || lane.counter > MAX_CTL_SEQ {
            return Err(E2eError::Counter);
        }
        let plaintext = aead_open(&lane.cipher, lane.counter, head, body)?;
        lane.counter += 1;
        Ok((kind, plaintext))
    }
}

impl fmt::Debug for MediaOpener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaOpener")
            .field("video", &self.video.counter)
            .field("audio", &self.audio.counter)
            .field("dead", &self.dead)
            .finish_non_exhaustive()
    }
}

/// Anything that does not start with `BPE1` is an unsealed frame.
fn check_magic(record: &[u8]) -> Result<(), E2eError> {
    if record.get(..MAGIC.len()) == Some(MAGIC) {
        Ok(())
    } else {
        Err(E2eError::Plain)
    }
}

fn counter_of(head: &[u8]) -> u64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&head[8..MEDIA_PREFIX_LEN]);
    u64::from_be_bytes(bytes)
}

/// An HMAC-SHA256 under the open key over `signed` (the prefix and the salt).
fn open_mac(keys: &E2eKeys, signed: &[u8]) -> Result<Hmac<Sha256>, E2eError> {
    let key = media_open_key(keys.root(E2eChannel::Video, E2eDirection::PcToViewer))?;
    let mut mac =
        <Hmac<Sha256> as Mac>::new_from_slice(&key[..]).map_err(|_| E2eError::Internal)?;
    mac.update(signed);
    Ok(mac)
}

/// The salt of an open record: exactly 80 bytes, a tag that verifies (checked in constant time
/// before anything else is read), type 0, reserved bytes zero, counter 0.
fn parse_open(keys: &E2eKeys, record: &[u8]) -> Result<[u8; SALT_LEN], E2eError> {
    check_magic(record)?;
    if record.len() != MEDIA_OPEN_LEN {
        return Err(E2eError::Open);
    }
    let (signed, tag) = record.split_at(OPEN_SIGNED_LEN);
    open_mac(keys, signed)?
        .verify_slice(tag)
        .map_err(|_| E2eError::Open)?;
    let (head, body) = signed.split_at(MEDIA_PREFIX_LEN);
    if head[4] != TYPE_OPEN || head[5..8] != [0; 3] || counter_of(head) != 0 {
        return Err(E2eError::Open);
    }
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(body);
    Ok(salt)
}
