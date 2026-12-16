//! The trust rules for BubblePlay updates, with no I/O of its own.
//!
//! An update is described by a small manifest signed with ed25519 (`manifest`). A client accepts an update only
//! when the signature verifies against a compiled-in key, the version is strictly newer than the running one and
//! well formed (`version`), the download address stays on GitHub over HTTPS (`policy`), and the file it is about
//! to run has the size and SHA-256 the manifest names (`policy::verify_installer`).

mod http;
mod manifest;
mod policy;
#[cfg(feature = "testing")]
pub mod testing;
mod version;

pub use http::{next_hop, Hop, MAX_HOPS};
pub use manifest::{
    open_envelope, sign_envelope, signing_input, Manifest, TrustedKey, MAX_ENVELOPE_BYTES,
    SIGNING_DOMAIN,
};
pub use policy::{
    check_newer, check_not_older, check_url, installer_url, verify_installer, DOWNLOAD_HOSTS,
    MANIFEST_URL, MAX_INSTALLER_BYTES,
};
pub use version::Version;

/// Why an update was refused. Every case is a hard stop: the caller keeps the running version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The manifest envelope is oversized, not JSON, or lacks a field.
    MalformedManifest(&'static str),
    /// No compiled-in key has the manifest's key id (or no keys are compiled in at all).
    UnknownKey(String),
    /// The signature does not verify under the named key.
    BadSignature,
    /// The version text is not a strict release version.
    BadVersion(String),
    /// The offered version is not newer than the running one.
    NotNewer { offered: String, running: String },
    /// The installer file name is not the one this version has.
    BadFileName(String),
    /// The size is zero or beyond the cap.
    BadSize(u64),
    /// The SHA-256 text is not 64 lowercase hex digits.
    BadHashText,
    /// The address is not HTTPS, names a host off the allow-list, or carries credentials or a port.
    BadUrl(String),
    /// The file's size differs from the manifest.
    SizeMismatch { expected: u64, actual: u64 },
    /// The file's SHA-256 differs from the manifest.
    HashMismatch,
    /// Reading the file failed.
    Io(String),
    /// The server answered with a status that is neither success nor a followable redirect (0 = unreadable).
    HttpStatus(u16),
    /// More redirects than MAX_HOPS.
    TooManyRedirects,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::MalformedManifest(why) => write!(f, "update manifest is malformed ({why})"),
            Refusal::UnknownKey(id) => write!(f, "update manifest key is not trusted ({id})"),
            Refusal::BadSignature => write!(f, "update manifest signature does not verify"),
            Refusal::BadVersion(v) => write!(f, "update version is malformed ({v})"),
            Refusal::NotNewer { offered, running } => {
                write!(f, "update {offered} is not newer than {running}")
            }
            Refusal::BadFileName(n) => write!(f, "update file name is not accepted ({n})"),
            Refusal::BadSize(n) => write!(f, "update size is not accepted ({n})"),
            Refusal::BadHashText => write!(f, "update hash is malformed"),
            Refusal::BadUrl(u) => write!(f, "update address is not accepted ({u})"),
            Refusal::SizeMismatch { expected, actual } => write!(
                f,
                "update file is {actual} bytes, the manifest says {expected}"
            ),
            Refusal::HashMismatch => write!(f, "update file does not match the manifest hash"),
            Refusal::Io(e) => write!(f, "update file could not be read ({e})"),
            Refusal::HttpStatus(code) => write!(f, "the update server answered {code}"),
            Refusal::TooManyRedirects => write!(f, "the update server redirected too often"),
        }
    }
}

impl std::error::Error for Refusal {}
