//! The signed update manifest.
//!
//! One small JSON file: `{"payload":"<base64 JSON>","keyId":"<id>","sig":"<base64 ed25519>"}`. The signature covers
//! `SIGNING_DOMAIN` followed by the payload bytes, so a signature for another purpose never verifies here. The
//! payload names the version, the installer file, its size and SHA-256.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::version::Version;
use crate::Refusal;

pub const SIGNING_DOMAIN: &[u8] = b"BubblePlay update manifest v1\n";
pub const MAX_ENVELOPE_BYTES: usize = 16 * 1024;
const SCHEMA: &str = "bubbleplay.update.v1";

/// A public key the client trusts. A build carries two slots so a key can be rotated: ship the next key one
/// release before signing with it.
#[derive(Debug, Clone, Copy)]
pub struct TrustedKey {
    pub id: &'static str,
    pub public: [u8; 32],
}

#[derive(Debug, Serialize, Deserialize)]
struct Envelope {
    payload: String,
    #[serde(rename = "keyId")]
    key_id: String,
    sig: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Payload {
    schema: String,
    version: String,
    file: String,
    size: u64,
    sha256: String,
    published: String,
}

/// A manifest whose signature, version, file name, size and hash text have all been checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub version: Version,
    pub file: String,
    pub size: u64,
    pub sha256: [u8; 32],
    pub published: String,
}

pub fn signing_input(payload: &[u8]) -> Vec<u8> {
    let mut input = Vec::with_capacity(SIGNING_DOMAIN.len() + payload.len());
    input.extend_from_slice(SIGNING_DOMAIN);
    input.extend_from_slice(payload);
    input
}

fn decode(text: &str, what: &'static str) -> Result<Vec<u8>, Refusal> {
    STANDARD
        .decode(text)
        .map_err(|_| Refusal::MalformedManifest(what))
}

fn parse_hash(text: &str) -> Result<[u8; 32], Refusal> {
    if text.len() != 64
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Refusal::BadHashText);
    }
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        let pair = std::str::from_utf8(pair).map_err(|_| Refusal::BadHashText)?;
        *slot = u8::from_str_radix(pair, 16).map_err(|_| Refusal::BadHashText)?;
    }
    Ok(out)
}

/// The installer a version has: `BubblePlay-Setup-<version>.exe`, nothing else.
pub(crate) fn expected_file_name(version: &Version) -> String {
    format!("BubblePlay-Setup-{}.exe", version.as_str())
}

/// Verify an envelope against the trusted keys and return the checked manifest.
pub fn open_envelope(bytes: &[u8], keys: &[TrustedKey]) -> Result<Manifest, Refusal> {
    if bytes.len() > MAX_ENVELOPE_BYTES {
        return Err(Refusal::MalformedManifest("too large"));
    }
    let envelope: Envelope =
        serde_json::from_slice(bytes).map_err(|_| Refusal::MalformedManifest("not a manifest"))?;
    let key = keys
        .iter()
        .find(|k| k.id == envelope.key_id)
        .ok_or_else(|| Refusal::UnknownKey(envelope.key_id.chars().take(32).collect()))?;
    let verifying = VerifyingKey::from_bytes(&key.public)
        .map_err(|_| Refusal::UnknownKey(key.id.to_string()))?;
    let sig_bytes: [u8; 64] = decode(&envelope.sig, "signature")?
        .try_into()
        .map_err(|_| Refusal::MalformedManifest("signature length"))?;
    let payload = decode(&envelope.payload, "payload")?;
    verifying
        .verify_strict(&signing_input(&payload), &Signature::from_bytes(&sig_bytes))
        .map_err(|_| Refusal::BadSignature)?;
    let payload: Payload =
        serde_json::from_slice(&payload).map_err(|_| Refusal::MalformedManifest("payload"))?;
    if payload.schema != SCHEMA {
        return Err(Refusal::MalformedManifest("schema"));
    }
    let version = Version::parse(&payload.version)?;
    if payload.file != expected_file_name(&version) {
        return Err(Refusal::BadFileName(
            payload.file.chars().take(96).collect(),
        ));
    }
    if payload.size == 0 || payload.size > crate::MAX_INSTALLER_BYTES {
        return Err(Refusal::BadSize(payload.size));
    }
    Ok(Manifest {
        version,
        file: payload.file,
        size: payload.size,
        sha256: parse_hash(&payload.sha256)?,
        published: payload.published,
    })
}

/// Sign a manifest (release tooling and tests; the client never holds a signing key).
pub fn sign_envelope(
    key_id: &str,
    signing: &SigningKey,
    version: &str,
    size: u64,
    sha256_hex: &str,
    published: &str,
) -> Result<Vec<u8>, Refusal> {
    let parsed = Version::parse(version)?;
    let payload = serde_json::to_vec(&Payload {
        schema: SCHEMA.to_string(),
        version: version.to_string(),
        file: expected_file_name(&parsed),
        size,
        sha256: sha256_hex.to_string(),
        published: published.to_string(),
    })
    .map_err(|_| Refusal::MalformedManifest("payload"))?;
    let sig = signing.sign(&signing_input(&payload));
    let envelope = Envelope {
        payload: STANDARD.encode(&payload),
        key_id: key_id.to_string(),
        sig: STANDARD.encode(sig.to_bytes()),
    };
    serde_json::to_vec_pretty(&envelope).map_err(|_| Refusal::MalformedManifest("envelope"))
}
