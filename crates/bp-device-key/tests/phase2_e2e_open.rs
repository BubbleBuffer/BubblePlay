//! The media open record is authenticated: an 80-byte record whose HMAC-SHA256 tag, under a key
//! derived from the pc-to-viewer video root, covers the prefix and the salt. Checked against
//! `fixtures/relay-e2ee-contract.json`.

#![cfg(feature = "phase2")]

use std::fs;
use std::path::PathBuf;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use bp_device_key::phase2::{
    media_open_key, E2eChannel, E2eDirection, E2eError, E2eKeys, EphemeralSecret, MediaOpener,
    MediaSealer, SeenSalts, MEDIA_OPEN_LEN,
};
use serde_json::Value;

fn load(relative: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative);
    let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("read fixture: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("parse fixture: {error}"))
}

fn unhex(value: &Value) -> Vec<u8> {
    let digits = value.as_str().unwrap_or_default();
    (0..digits.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap_or_default())
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn array<const N: usize>(bytes: Vec<u8>) -> [u8; N] {
    bytes.try_into().unwrap_or([0; N])
}

fn session_keys(fixture: &Value) -> E2eKeys {
    let handshake = &load("../../fixtures/device-keys-contract.json")["handshake"];
    let private = array(unhex(&handshake["pc"]["ephemeralPrivateHex"]));
    let public = URL_SAFE_NO_PAD
        .decode(
            handshake["viewer"]["ephemeral"]
                .as_str()
                .unwrap_or_default(),
        )
        .unwrap_or_default();
    let shared = EphemeralSecret::from_bytes(private).diffie_hellman(&array(public));
    let h = array(unhex(&fixture["inputs"]["transcriptHashHex"]));
    match shared.map(|secret| E2eKeys::derive(&secret, &h)) {
        Ok(Ok(keys)) => keys,
        _ => panic!("session keys"),
    }
}

fn open_socket(keys: &E2eKeys, record: &[u8]) -> Result<MediaOpener, E2eError> {
    MediaOpener::open_socket(keys, record, &mut SeenSalts::new())
}

#[test]
fn the_open_record_is_authenticated() {
    let fixture = load("../../fixtures/relay-e2ee-contract.json");
    let media = &fixture["media"];
    let keys = session_keys(&fixture);
    let record = unhex(&media["openRecordHex"]);
    assert_eq!(record.len(), MEDIA_OPEN_LEN);
    assert_eq!(MEDIA_OPEN_LEN, 80);

    // The open key and the whole record are the fixture's.
    let root = keys.root(E2eChannel::Video, E2eDirection::PcToViewer);
    let key = media_open_key(root).map(|key| hex(&key[..]));
    let expected = media["openKeyHex"].as_str().unwrap_or_default();
    assert_eq!(key, Ok(expected.to_owned()));
    let salt = array(unhex(&media["saltHex"]));
    let sealed = MediaSealer::new(&keys, salt).map(|(_, open)| open.to_vec());
    assert_eq!(sealed, Ok(record.clone()));
    assert!(open_socket(&keys, &record).is_ok());

    // A flipped tag byte, a flipped salt byte and a record without a tag are each refused.
    let mut bad_tag = record.clone();
    bad_tag[MEDIA_OPEN_LEN - 1] ^= 1;
    assert_eq!(bad_tag, unhex(&media["tamperedTagOpenRecordHex"]));
    let mut bad_salt = record.clone();
    bad_salt[20] ^= 1;
    let untagged = &record[..48];
    for (name, case) in [
        ("tag", &bad_tag[..]),
        ("salt", &bad_salt[..]),
        ("none", untagged),
    ] {
        assert_eq!(
            open_socket(&keys, case).map(|_| ()),
            Err(E2eError::Open),
            "{name}"
        );
    }

    // The first record must be an open record: a sealed record is refused, an unsealed one is
    // an unsealed frame.
    let sealed_first = unhex(&media["records"][0]["recordHex"]);
    let plain_first = unhex(&media["records"][0]["plaintextHex"]);
    assert_eq!(
        open_socket(&keys, &sealed_first).map(|_| ()),
        Err(E2eError::Open)
    );
    assert_eq!(
        open_socket(&keys, &plain_first).map(|_| ()),
        Err(E2eError::Plain)
    );

    // A valid tag with a salt seen before is a salt refusal, not an open refusal.
    let mut seen = SeenSalts::new();
    assert!(MediaOpener::open_socket(&keys, &record, &mut seen).is_ok());
    let again = MediaOpener::open_socket(&keys, &record, &mut seen);
    assert_eq!(again.map(|_| ()), Err(E2eError::Salt));
}
