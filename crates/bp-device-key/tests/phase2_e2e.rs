//! Checks relay end-to-end sealing (`phase2::e2e`) against `fixtures/relay-e2ee-contract.json`
//! and refuses the crate-level cases of its `refuse` list. The Node reference is
//! `tools/relay-e2ee/gen-contract.mjs`; the design is `docs/architecture/relay-e2ee.md`.

#![cfg(feature = "phase2")]

use std::fmt::Debug;
use std::fs;
use std::path::PathBuf;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use bp_device_key::phase2::{
    file_stream_key, media_stream_key, ChannelMode, E2eChannel, E2eDirection, E2eError, E2eKeys,
    EphemeralSecret, FileOpener, FileSealer, MediaKind, MediaOpener, MediaSealer, SeenSalts,
    SessionCaps, CAP_FILE, CAP_MEDIA, FILE_CHUNK,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn load(relative: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative);
    let text = ok(fs::read_to_string(&path), "read fixture");
    ok(serde_json::from_str(&text), "parse fixture")
}

fn ok<T, E: Debug>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{what}: {error:?}"),
    }
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not a string: {value}"))
}

fn number(value: &Value) -> u64 {
    value
        .as_u64()
        .unwrap_or_else(|| panic!("not a number: {value}"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(value: &Value) -> Vec<u8> {
    let digits = text(value);
    (0..digits.len())
        .step_by(2)
        .map(|at| ok(u8::from_str_radix(&digits[at..at + 2], 16), "hex"))
        .collect()
}

fn array<const N: usize>(bytes: Vec<u8>) -> [u8; N] {
    ok(bytes.try_into(), "array length")
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Everything the vectors share: the fixture, the session keys and the other session's keys.
struct World {
    fixture: Value,
    keys: E2eKeys,
    other: E2eKeys,
}

fn world() -> World {
    let fixture = load("../../fixtures/relay-e2ee-contract.json");
    let handshake = load("../../fixtures/device-keys-contract.json")["handshake"].clone();
    // The shared secret is the X25519 of the fixture's own ephemeral keys, as in a session.
    let private = array(unhex(&handshake["pc"]["ephemeralPrivateHex"]));
    let viewer_public = array(ok(
        URL_SAFE_NO_PAD.decode(text(&handshake["viewer"]["ephemeral"])),
        "base64url",
    ));
    let shared = ok(
        EphemeralSecret::from_bytes(private).diffie_hellman(&viewer_public),
        "shared secret",
    );
    let inputs = &fixture["inputs"];
    assert_eq!(hex(shared.as_bytes()), text(&inputs["sharedSecretHex"]));
    let h = array(unhex(&inputs["transcriptHashHex"]));
    let other_h = array(unhex(&inputs["otherSessionTranscriptHashHex"]));
    World {
        keys: ok(E2eKeys::derive(&shared, &h), "keys"),
        other: ok(E2eKeys::derive(&shared, &other_h), "other keys"),
        fixture,
    }
}

fn salt_of(value: &Value) -> [u8; 32] {
    array(unhex(value))
}

fn media_record(world: &World, index: usize) -> Vec<u8> {
    unhex(&world.fixture["media"]["records"][index]["recordHex"])
}

fn media_plaintext(world: &World, index: usize) -> Vec<u8> {
    unhex(&world.fixture["media"]["records"][index]["plaintextHex"])
}

fn open_record(world: &World) -> Vec<u8> {
    unhex(&world.fixture["media"]["openRecordHex"])
}

/// A media socket the way the viewer starts one: the fixture's open record, a fresh salt set.
fn media_socket(keys: &E2eKeys, world: &World) -> (MediaOpener, SeenSalts) {
    let mut seen = SeenSalts::new();
    let opener = ok(
        MediaOpener::open_socket(keys, &open_record(world), &mut seen),
        "open socket",
    );
    (opener, seen)
}

/// The fixture's file, cut and sealed again (`content`, then the two payloads).
fn file_content(world: &World) -> Vec<u8> {
    let size = number(&world.fixture["file"]["size"]) as usize;
    (0..size).map(|at| (at % 251) as u8).collect()
}

fn file_sealer(world: &World) -> FileSealer {
    let file = &world.fixture["file"];
    ok(
        FileSealer::new(
            &world.keys,
            E2eDirection::ViewerToPc,
            text(&file["batchId"]),
            number(&file["batchIndex"]),
            number(&file["size"]),
            salt_of(&file["saltHex"]),
        ),
        "file sealer",
    )
}

fn file_header(world: &World, seq: usize) -> [u8; 16] {
    array(unhex(&world.fixture["file"]["chunks"][seq]["headerHex"]))
}

fn file_opener(world: &World, direction: E2eDirection, index: u64) -> FileOpener {
    let file = &world.fixture["file"];
    ok(
        FileOpener::new(
            &world.keys,
            direction,
            text(&file["batchId"]),
            index,
            number(&file["size"]),
        ),
        "file opener",
    )
}

fn file_payloads(world: &World) -> Vec<Vec<u8>> {
    let content = file_content(world);
    let mut sealer = file_sealer(world);
    (0..2)
        .map(|seq| {
            let from = (seq * FILE_CHUNK).min(content.len());
            let to = ((seq + 1) * FILE_CHUNK).min(content.len());
            let header = file_header(world, seq);
            ok(sealer.seal_chunk(header, &content[from..to]), "seal chunk")
        })
        .collect()
}

#[test]
fn fixture_vectors() {
    let world = world();
    check_root_keys(&world);
    check_media(&world);
    check_file(&world);
}

fn check_root_keys(world: &World) {
    for root in world.fixture["rootKeys"].as_array().into_iter().flatten() {
        let channel = match text(&root["channel"]) {
            "video" => E2eChannel::Video,
            "audio" => E2eChannel::Audio,
            _ => E2eChannel::File,
        };
        let direction = match text(&root["direction"]) {
            "pc-to-viewer" => E2eDirection::PcToViewer,
            _ => E2eDirection::ViewerToPc,
        };
        let key = world.keys.root(channel, direction);
        assert_eq!(hex(key), text(&root["keyHex"]), "{}", text(&root["info"]));
    }
    let video = world.keys.root(E2eChannel::Video, E2eDirection::PcToViewer);
    let other = world
        .other
        .root(E2eChannel::Video, E2eDirection::PcToViewer);
    assert_eq!(
        hex(other),
        text(&world.fixture["otherSessionVideoRootKeyHex"])
    );
    assert_ne!(video, other);
}

/// Stream keys, the open record, and every record sealed and then opened again.
fn check_media(world: &World) {
    let media = &world.fixture["media"];
    let salt = salt_of(&media["saltHex"]);
    for (channel, expected) in [
        (E2eChannel::Video, &media["videoKeyHex"]),
        (E2eChannel::Audio, &media["audioKeyHex"]),
    ] {
        let root = world.keys.root(channel, E2eDirection::PcToViewer);
        let key = ok(media_stream_key(root, &salt), "media key");
        assert_eq!(hex(&key[..]), text(expected));
    }
    let (mut sealer, open) = ok(MediaSealer::new(&world.keys, salt), "media sealer");
    assert_eq!(hex(&open), text(&media["openRecordHex"]));
    let (mut opener, _seen) = media_socket(&world.keys, world);
    for (index, record) in media["records"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let kind = match text(&record["type"]) {
            "video" => MediaKind::Video,
            _ => MediaKind::Audio,
        };
        let plaintext = media_plaintext(world, index);
        let sealed = ok(sealer.seal(kind, &plaintext), "seal");
        assert_eq!(sealed, media_record(world, index), "record {index}");
        assert_eq!(ok(opener.open(&sealed), "open"), (kind, plaintext));
    }
}

/// The stream key, the chunk payloads, and the content back from them.
fn check_file(world: &World) {
    let file = &world.fixture["file"];
    let root = world.keys.root(E2eChannel::File, E2eDirection::ViewerToPc);
    let salt = salt_of(&file["saltHex"]);
    let key = ok(
        file_stream_key(root, &salt, text(&file["batchId"]), 1),
        "file key",
    );
    assert_eq!(hex(&key[..]), text(&file["keyHex"]));
    let payloads = file_payloads(world);
    for (chunk, payload) in file["chunks"]
        .as_array()
        .into_iter()
        .flatten()
        .zip(&payloads)
    {
        assert_eq!(payload.len() as u64, number(&chunk["payloadLength"]));
        assert_eq!(sha256_hex(payload), text(&chunk["payloadSha256Hex"]));
        assert_eq!(hex(&payload[..64]), text(&chunk["payloadHeadHex"]));
    }
    assert_eq!(file_sealer(world).chunk_count(), 2);
    let mut seen = SeenSalts::new();
    let mut opener = file_opener(world, E2eDirection::ViewerToPc, 1);
    let mut content = Vec::new();
    for (seq, payload) in payloads.iter().enumerate() {
        let header = file_header(world, seq);
        content.extend(ok(
            opener.open_chunk(header, payload, &mut seen),
            "open chunk",
        ));
    }
    ok(opener.finish(), "finish");
    assert_eq!(content, file_content(world));
    assert_eq!(sha256_hex(&content), text(&file["contentSha256Hex"]));
}

/// Flips the bit in `record` at `at`.
fn flipped(record: &[u8], at: usize) -> Vec<u8> {
    let mut changed = record.to_vec();
    changed[at] ^= 1;
    changed
}

#[test]
fn media_refusals() {
    let world = world();
    let (r0, r1, r2) = (
        media_record(&world, 0),
        media_record(&world, 1),
        media_record(&world, 2),
    );
    let mut wrong_channel = r1.clone();
    wrong_channel[4] = 1;
    // (case, records delivered to a fresh socket, the failure of the last one)
    let cases: Vec<(&str, Vec<Vec<u8>>, E2eError)> = vec![
        ("tampered", vec![flipped(&r0, r0.len() - 1)], E2eError::Open),
        ("tampered-prefix", vec![flipped(&r0, 15)], E2eError::Counter),
        (
            "replayed",
            vec![r0.clone(), r2.clone(), r0.clone()],
            E2eError::Counter,
        ),
        ("reordered", vec![r2.clone()], E2eError::Counter),
        (
            "plain-when-agreed",
            vec![media_plaintext(&world, 0)],
            E2eError::Plain,
        ),
        (
            "second-open",
            vec![r0.clone(), open_record(&world)],
            E2eError::Open,
        ),
        ("wrong-channel", vec![wrong_channel], E2eError::Open),
        ("reserved-bytes", vec![flipped(&r0, 6)], E2eError::Open),
        (
            "open-type-on-sealed-record",
            vec![flipped(&r0, 4)],
            E2eError::Open,
        ),
        ("short", vec![r0[..20].to_vec()], E2eError::Open),
    ];
    for (name, records, expected) in cases {
        let (mut opener, _seen) = media_socket(&world.keys, &world);
        for (at, record) in records.iter().enumerate() {
            let result = opener.open(record);
            if at + 1 < records.len() {
                assert!(result.is_ok(), "{name}: record {at} is valid");
            } else {
                assert_eq!(result.map(|_| ()), Err(expected), "{name}");
            }
        }
        // A failure ends the socket: even a valid record is refused now.
        assert_eq!(
            opener.open(&r0).map(|_| ()),
            Err(E2eError::Closed),
            "{name}"
        );
    }

    // The same bytes under another session's keys do not open.
    let (mut other, _seen) = media_socket(&world.other, &world);
    assert_eq!(
        other.open(&r0).map(|_| ()),
        Err(E2eError::Open),
        "cross-session"
    );

    // The first record must be a well-formed open record.
    let mut seen = SeenSalts::new();
    let mut open_with =
        |record: &[u8]| MediaOpener::open_socket(&world.keys, record, &mut seen).map(|_| ());
    assert_eq!(open_with(&r0), Err(E2eError::Open), "sealed record first");
    assert_eq!(open_with(&media_plaintext(&world, 0)), Err(E2eError::Plain));
    assert_eq!(
        open_with(&flipped(&open_record(&world), 15)),
        Err(E2eError::Open)
    );
    assert_eq!(open_with(&open_record(&world)[..40]), Err(E2eError::Open));
    // A salt seen on one media socket is refused on the next, unless the first was refused.
    assert_eq!(open_with(&open_record(&world)), Ok(()));
    assert_eq!(
        open_with(&open_record(&world)),
        Err(E2eError::Salt),
        "salt-reused"
    );
}

fn file_case(world: &World, name: &str) -> Result<(), E2eError> {
    let payloads = file_payloads(world);
    let header = |seq| file_header(world, seq);
    let mut seen = SeenSalts::new();
    let mut opener = file_opener(world, E2eDirection::ViewerToPc, 1);
    match name {
        "file-swapped" => {
            let mut other = file_opener(world, E2eDirection::ViewerToPc, 0);
            other
                .open_chunk(header(0), &payloads[0], &mut seen)
                .map(|_| ())
        }
        "wrong-direction" => {
            let mut other = file_opener(world, E2eDirection::PcToViewer, 1);
            other
                .open_chunk(header(0), &payloads[0], &mut seen)
                .map(|_| ())
        }
        "file-truncated" => {
            ok(
                opener.open_chunk(header(0), &payloads[0], &mut seen),
                "chunk 0",
            );
            opener.finish()
        }
        "extra-chunk" => {
            for (seq, payload) in payloads.iter().enumerate() {
                ok(opener.open_chunk(header(seq), payload, &mut seen), "chunk");
            }
            ok(opener.finish(), "finish");
            let mut third = header(1);
            third[12] = 2;
            opener
                .open_chunk(third, &payloads[1], &mut seen)
                .map(|_| ())
        }
        "out-of-order" => opener
            .open_chunk(header(1), &payloads[1], &mut seen)
            .map(|_| ()),
        "tampered-payload" => {
            let tampered = flipped(&payloads[0], 100);
            opener
                .open_chunk(header(0), &tampered, &mut seen)
                .map(|_| ())
        }
        "tampered-header" => {
            let mut changed = header(0);
            changed[8] ^= 1;
            opener
                .open_chunk(changed, &payloads[0], &mut seen)
                .map(|_| ())
        }
        "short-chunk" => opener
            .open_chunk(header(0), &payloads[0][..1000], &mut seen)
            .map(|_| ()),
        "file-salt-reused" => {
            ok(
                opener.open_chunk(header(0), &payloads[0], &mut seen),
                "chunk 0",
            );
            let mut second = file_opener(world, E2eDirection::ViewerToPc, 1);
            second
                .open_chunk(header(0), &payloads[0], &mut seen)
                .map(|_| ())
        }
        _ => {
            // salt-reused-across-channels: the salt is already taken by a media socket.
            let salt = salt_of(&world.fixture["file"]["saltHex"]);
            ok(seen.admit(&salt), "media salt");
            opener
                .open_chunk(header(0), &payloads[0], &mut seen)
                .map(|_| ())
        }
    }
}

#[test]
fn file_refusals() {
    let world = world();
    let cases = [
        ("file-swapped", E2eError::Open),
        ("wrong-direction", E2eError::Open),
        ("file-truncated", E2eError::Incomplete),
        ("extra-chunk", E2eError::Counter),
        ("out-of-order", E2eError::Counter),
        ("tampered-payload", E2eError::Open),
        ("tampered-header", E2eError::Open),
        ("short-chunk", E2eError::Open),
        ("file-salt-reused", E2eError::Salt),
        ("salt-reused-across-channels", E2eError::Salt),
    ];
    for (name, expected) in cases {
        assert_eq!(file_case(&world, name), Err(expected), "{name}");
    }

    // The sender cannot skip a chunk, repeat one or hand over the wrong number of bytes.
    let content = file_content(&world);
    let mut sealer = file_sealer(&world);
    let first = &content[..FILE_CHUNK];
    assert_eq!(
        sealer.seal_chunk(file_header(&world, 1), first),
        Err(E2eError::Counter)
    );
    assert_eq!(
        sealer.seal_chunk(file_header(&world, 0), &first[1..]),
        Err(E2eError::Invalid)
    );
    ok(sealer.seal_chunk(file_header(&world, 0), first), "chunk 0");
    assert_eq!(
        sealer.seal_chunk(file_header(&world, 0), first),
        Err(E2eError::Counter)
    );
}

#[test]
fn caps_are_fixed_by_the_first_message() {
    let local = [CAP_MEDIA, CAP_FILE];
    assert_eq!(
        ChannelMode::negotiate(&local, &[CAP_MEDIA], CAP_MEDIA),
        ChannelMode::Sealed
    );
    assert_eq!(
        ChannelMode::negotiate(&local, &[CAP_MEDIA], CAP_FILE),
        ChannelMode::Plain
    );
    assert_eq!(
        ChannelMode::negotiate(&[CAP_FILE], &local, CAP_MEDIA),
        ChannelMode::Plain
    );

    let mut caps = SessionCaps::new(&local);
    // Before the peer's caps nothing may be sent or accepted.
    assert_eq!(caps.mode(CAP_MEDIA), None);
    assert!(caps.set_peer(&[CAP_MEDIA]));
    assert_eq!(caps.mode(CAP_MEDIA), Some(ChannelMode::Sealed));
    // A later message can neither lower nor raise the caps.
    assert!(!caps.set_peer::<&str>(&[]));
    assert!(!caps.set_peer(&[CAP_FILE]));
    assert_eq!(caps.mode(CAP_MEDIA), Some(ChannelMode::Sealed));
    assert_eq!(caps.mode(CAP_FILE), Some(ChannelMode::Plain));
}
