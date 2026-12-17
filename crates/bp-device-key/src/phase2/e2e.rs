//! Relay end-to-end sealing of media and file bytes: the root keys, the capability negotiation,
//! the session-long set of stream salts, and the media records and file chunks built on them.
//!
//! The format is fixed by `docs/architecture/relay-e2ee.md` and checked against
//! `fixtures/relay-e2ee-contract.json` by `tests/phase2_e2e.rs`. It reuses the ctl key schedule
//! (X25519 shared secret, handshake transcript hash `H` as the HKDF salt) and the ctl nonce
//! layout (4 zero bytes, then the record counter as u64 big-endian).
//!
//! There is no RNG here: the sender of a stream passes in its 32-byte random salt. Secrets are
//! zeroized on drop and never printed by `Debug`. Errors name the failed check and carry no
//! content.

use std::collections::HashSet;
use std::fmt;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use super::{ctl_nonce, SharedSecret};

mod file;
mod media;

pub use file::*;
pub use media::*;

/// The capability of the media socket (video and audio records).
pub const CAP_MEDIA: &str = "media-aead-v1";
/// The capability of the file socket (sealed chunks).
pub const CAP_FILE: &str = "file-aead-v1";
/// The length of a stream salt.
pub const SALT_LEN: usize = 32;

const INFO_ROOT: &str = "bubbleplay-e2e-v1";
const TAG_LEN: usize = 16;

// ---------------------------------------------------------------------------------------------
// Errors

/// Why a record, chunk or stream was refused. The variants name the check, never content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum E2eError {
    /// The record did not authenticate or is malformed: a bad tag, a short record, a bad prefix
    /// (reserved bytes, unknown type), a second open record or a wrong chunk length.
    Open,
    /// The counter is not the exact next one for its stream, an extra chunk, or the counter limit.
    Counter,
    /// A salt that was already seen in this session.
    Salt,
    /// An unsealed frame on a channel that was agreed as sealed.
    Plain,
    /// A file stream that ended before all its chunks were opened.
    Incomplete,
    /// An earlier failure ended this stream.
    Closed,
    /// A caller mistake: a chunk of the wrong length, or a file too large to number.
    Invalid,
    /// The cipher or key derivation failed, which cannot happen for valid inputs.
    Internal,
}

impl E2eError {
    /// The name the log gets for this failure (`e2ee-open`, `e2ee-counter`, `e2ee-salt`,
    /// `e2ee-plain`, and a name per other check).
    pub const fn log_name(self) -> &'static str {
        match self {
            Self::Open | Self::Closed => "e2ee-open",
            Self::Counter => "e2ee-counter",
            Self::Salt => "e2ee-salt",
            Self::Plain => "e2ee-plain",
            Self::Incomplete => "e2ee-incomplete",
            Self::Invalid => "e2ee-input",
            Self::Internal => "e2ee-internal",
        }
    }
}

impl fmt::Display for E2eError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.log_name())
    }
}

impl std::error::Error for E2eError {}

// ---------------------------------------------------------------------------------------------
// Capabilities

/// Whether a channel is sealed. Decided once per session from the caps of both sides and handed
/// to the code that reads and writes that socket; there is no per-frame check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelMode {
    Plain,
    Sealed,
}

impl ChannelMode {
    /// `Sealed` when both sides list `cap`.
    pub fn negotiate<L: AsRef<str>, P: AsRef<str>>(
        local_caps: &[L],
        peer_caps: &[P],
        cap: &str,
    ) -> Self {
        let local = local_caps.iter().any(|item| item.as_ref() == cap);
        let peer = peer_caps.iter().any(|item| item.as_ref() == cap);
        if local && peer {
            Self::Sealed
        } else {
            Self::Plain
        }
    }
}

/// The caps of one session. The peer's caps are fixed by its first `caps` message; a later one
/// can neither lower nor raise them.
#[derive(Clone, Debug)]
pub struct SessionCaps {
    local: Vec<String>,
    peer: Option<Vec<String>>,
}

impl SessionCaps {
    pub fn new<S: AsRef<str>>(local_caps: &[S]) -> Self {
        Self {
            local: local_caps
                .iter()
                .map(|item| item.as_ref().to_owned())
                .collect(),
            peer: None,
        }
    }

    /// Records the peer's caps if this is its first `caps` message and returns `true`; any later
    /// message is ignored and returns `false`.
    pub fn set_peer<S: AsRef<str>>(&mut self, peer_caps: &[S]) -> bool {
        if self.peer.is_some() {
            return false;
        }
        self.peer = Some(
            peer_caps
                .iter()
                .map(|item| item.as_ref().to_owned())
                .collect(),
        );
        true
    }

    /// The mode of the channel for `cap`, or `None` while the peer's caps are not known yet:
    /// until then no media or file byte may be sent or accepted.
    pub fn mode(&self, cap: &str) -> Option<ChannelMode> {
        let peer = self.peer.as_ref()?;
        Some(ChannelMode::negotiate(&self.local, peer, cap))
    }
}

// ---------------------------------------------------------------------------------------------
// Salts

/// The salts a receiver has seen for as long as the session's keys live, across every media and
/// file stream in both directions. The caller owns one per session and hands it to every opener.
#[derive(Debug, Default)]
pub struct SeenSalts(HashSet<[u8; SALT_LEN]>);

impl SeenSalts {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `salt`; a salt seen before is refused.
    pub fn admit(&mut self, salt: &[u8; SALT_LEN]) -> Result<(), E2eError> {
        if self.0.insert(*salt) {
            Ok(())
        } else {
            Err(E2eError::Salt)
        }
    }

    pub fn contains(&self, salt: &[u8; SALT_LEN]) -> bool {
        self.0.contains(salt)
    }
}

// ---------------------------------------------------------------------------------------------
// Keys

/// The channel a root key belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum E2eChannel {
    Video,
    Audio,
    File,
}

impl E2eChannel {
    const fn label(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::File => "file",
        }
    }
}

/// The direction of a stream, named by the side that sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum E2eDirection {
    PcToViewer,
    ViewerToPc,
}

impl E2eDirection {
    const fn label(self) -> &'static str {
        match self {
            Self::PcToViewer => "pc-to-viewer",
            Self::ViewerToPc => "viewer-to-pc",
        }
    }
}

const CHANNELS: [E2eChannel; 3] = [E2eChannel::Video, E2eChannel::Audio, E2eChannel::File];
const DIRECTIONS: [E2eDirection; 2] = [E2eDirection::PcToViewer, E2eDirection::ViewerToPc];

/// The root keys of one session:
/// `K = HKDF-SHA256(ikm = shared secret, salt = H, info)` with info
/// `"bubbleplay-e2e-v1 <video|audio|file> <pc-to-viewer|viewer-to-pc>"`, for every channel and
/// direction. Zeroized on drop.
pub struct E2eKeys {
    roots: [Zeroizing<[u8; 32]>; 6],
}

impl E2eKeys {
    pub fn derive(shared: &SharedSecret, h: &[u8; 32]) -> Result<Self, E2eError> {
        let hkdf = Hkdf::<Sha256>::new(Some(&h[..]), shared.as_bytes());
        let mut roots: [Zeroizing<[u8; 32]>; 6] = std::array::from_fn(|_| Zeroizing::new([0; 32]));
        for channel in CHANNELS {
            for direction in DIRECTIONS {
                let info = format!("{INFO_ROOT} {} {}", channel.label(), direction.label());
                hkdf.expand(info.as_bytes(), &mut roots[slot(channel, direction)][..])
                    .map_err(|_| E2eError::Internal)?;
            }
        }
        Ok(Self { roots })
    }

    pub fn root(&self, channel: E2eChannel, direction: E2eDirection) -> &[u8; 32] {
        &self.roots[slot(channel, direction)]
    }
}

impl fmt::Debug for E2eKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("E2eKeys(..)")
    }
}

fn slot(channel: E2eChannel, direction: E2eDirection) -> usize {
    channel as usize * 2 + direction as usize
}

/// The key of one media socket: `HKDF(ikm = root, salt, info = "bubbleplay-e2e-v1 media-stream")`.
pub fn media_stream_key(
    root: &[u8; 32],
    salt: &[u8; SALT_LEN],
) -> Result<Zeroizing<[u8; 32]>, E2eError> {
    stream_key(root, salt, &format!("{INFO_ROOT} media-stream"))
}

/// The key of one file transfer:
/// `HKDF(ikm = root, salt, info = "bubbleplay-e2e-v1 file-stream <batchId> <index>")`.
pub fn file_stream_key(
    root: &[u8; 32],
    salt: &[u8; SALT_LEN],
    batch_id: &str,
    index: u64,
) -> Result<Zeroizing<[u8; 32]>, E2eError> {
    stream_key(
        root,
        salt,
        &format!("{INFO_ROOT} file-stream {batch_id} {index}"),
    )
}

/// The key that authenticates the media open record:
/// `HKDF(ikm = the pc-to-viewer video root, salt = empty, info = "bubbleplay-e2e-v1 media-open")`.
pub fn media_open_key(root: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>, E2eError> {
    let mut key = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(None, root)
        .expand(format!("{INFO_ROOT} media-open").as_bytes(), &mut key[..])
        .map_err(|_| E2eError::Internal)?;
    Ok(key)
}

fn stream_key(
    root: &[u8; 32],
    salt: &[u8; SALT_LEN],
    info: &str,
) -> Result<Zeroizing<[u8; 32]>, E2eError> {
    let mut key = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(&salt[..]), root)
        .expand(info.as_bytes(), &mut key[..])
        .map_err(|_| E2eError::Internal)?;
    Ok(key)
}

fn cipher_for(key: &[u8; 32]) -> Aes256Gcm {
    Aes256Gcm::new(key.into())
}

fn aead_seal(
    cipher: &Aes256Gcm,
    counter: u64,
    aad: &[u8],
    message: &[u8],
) -> Result<Vec<u8>, E2eError> {
    let nonce = ctl_nonce(counter);
    cipher
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: message, aad })
        .map_err(|_| E2eError::Internal)
}

fn aead_open(
    cipher: &Aes256Gcm,
    counter: u64,
    aad: &[u8],
    data: &[u8],
) -> Result<Vec<u8>, E2eError> {
    let nonce = ctl_nonce(counter);
    cipher
        .decrypt(Nonce::from_slice(&nonce), Payload { msg: data, aad })
        .map_err(|_| E2eError::Open)
}
