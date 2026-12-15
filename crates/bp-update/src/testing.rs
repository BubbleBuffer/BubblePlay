//! Keys and signed manifests for the tests of the crates that use this one (feature `testing`).

use ed25519_dalek::SigningKey;
use sha2::{Digest, Sha256};

use crate::{sign_envelope, TrustedKey};

fn signing(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

/// The public half of the test key made from `seed`.
pub fn trusted_key(id: &'static str, seed: u8) -> TrustedKey {
    TrustedKey {
        id,
        public: signing(seed).verifying_key().to_bytes(),
    }
}

/// A manifest for `version` and the given installer bytes, signed with the test key `seed` under `key_id`.
pub fn signed_manifest(key_id: &str, seed: u8, version: &str, installer: &[u8]) -> Vec<u8> {
    let hash: String = Sha256::digest(installer)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    sign_envelope(
        key_id,
        &signing(seed),
        version,
        installer.len() as u64,
        &hash,
        "2026-12-15T00:00:00Z",
    )
    .unwrap_or_default()
}
