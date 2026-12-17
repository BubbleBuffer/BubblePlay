//! Relay end-to-end sealing of the WSS media socket (docs/architecture/relay-e2ee.md): when the
//! session seals, what the host writes to the socket, and that nothing goes out before the
//! viewer's caps.

use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use bp_device_key::phase2::{E2eKeys, EphemeralSecret, MediaKind, MediaOpener, SeenSalts};
use serde_json::json;
use tungstenite::Message;

use super::tests::{
    b64_32, controller, controller_with_media_cap, ctl_json, fixture, handshake, hex32,
    viewer_sealer, Scratch,
};
use super::{HostProtocol, MediaWire};
use crate::audio::AudioFrame;
use crate::wss_v4::{decode_packet, V4Link, V4Submit};

const CAP: &str = "media-aead-v1";

/// The viewer's root keys for the fixture handshake, derived the way the viewer does: its own
/// ephemeral secret against the host's ephemeral public key, with the transcript hash.
fn viewer_keys() -> E2eKeys {
    let f = fixture();
    let handshake = &f["handshake"];
    let secret = EphemeralSecret::from_bytes(hex32(&handshake["viewer"]["ephemeralPrivateHex"]));
    let shared = secret
        .diffie_hellman(&b64_32(&handshake["pc"]["ephemeral"]))
        .expect("shared secret");
    E2eKeys::derive(&shared, &hex32(&handshake["transcriptHashHex"])).expect("keys")
}

/// The wire mode of a host after the handshake and the viewer's ctl messages: `caps` lists, with
/// an empty-named entry standing for a `ping` that is not caps.
fn wire_after(host_lists_cap: bool, caps: &[&[&str]]) -> (HostProtocol, Scratch, &'static str) {
    let scratch = Scratch::new();
    let (mut host, _ui) = if host_lists_cap {
        controller_with_media_cap(&scratch.list())
    } else {
        controller(&scratch.list(), true)
    };
    handshake(&mut host);
    let mut viewer = viewer_sealer();
    for list in caps {
        let message = match list.first() {
            Some(&"ping") => json!({"type": "ping"}),
            _ => json!({"type": "caps", "caps": list}),
        };
        host.receive(&ctl_json(&mut viewer, message)).unwrap();
    }
    let label = match host.media_wire() {
        MediaWire::NotReady => "not-ready",
        MediaWire::Plain => "plain",
        MediaWire::Sealed(_) => "sealed",
    };
    (host, scratch, label)
}

/// The mode follows the first `caps` of the viewer and the host's own list: sealed only when
/// both list `media-aead-v1`, nothing before the viewer's `caps`, and a later `caps` changes
/// nothing, and neither does a `caps` that is not the first ctl message.
#[test]
fn media_is_sealed_only_when_both_sides_list_the_cap() {
    let with: &[&str] = &["control-aead-v1", CAP];
    let without: &[&str] = &["control-aead-v1"];
    let ping: &[&str] = &["ping"];
    let cases: [(bool, &[&[&str]], &str); 9] = [
        (true, &[], "not-ready"),
        (false, &[], "not-ready"),
        (true, &[with], "sealed"),
        (true, &[without], "plain"),
        (false, &[with], "plain"),
        // The first `caps` fixes the viewer's caps: neither a lowering nor a raising counts.
        (true, &[with, without], "sealed"),
        (true, &[without, with], "plain"),
        // The first ctl message must be the `caps`: a ping first means no caps, whatever follows.
        (true, &[ping], "plain"),
        (true, &[ping, with], "plain"),
    ];
    for (host_lists_cap, caps, want) in cases {
        let (_host, _scratch, got) = wire_after(host_lists_cap, caps);
        assert_eq!(
            got, want,
            "host lists cap {host_lists_cap}, viewer caps {caps:?}"
        );
    }
}

fn audio_frame() -> AudioFrame {
    AudioFrame {
        seq: 7,
        capture_ts_us: 1_000_000,
        discontinuity: false,
        samples: crate::audio::FRAME_SAMPLES_20MS,
        payload: vec![0xfc, 0xff, 0xfe],
    }
}

/// What a relay stand-in receives from a host media link that serves two media peers in turn:
/// the binary messages each peer gets, in order. The host sends one audio packet and one video
/// frame to each peer.
fn media_messages(keys: Option<std::sync::Arc<E2eKeys>>) -> Vec<Vec<Vec<u8>>> {
    let sealed = keys.is_some();
    // An open record, then the two sealed records; or just the two frames.
    let per_peer = if sealed { 3 } else { 2 };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let (peer_tx, peer_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<Vec<Vec<Vec<u8>>>>();
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        let mut peers = Vec::new();
        for _ in 0..2 {
            peer_rx.recv().unwrap();
            ws.send(Message::text(r#"{"type":"media-peer","present":true}"#))
                .unwrap();
            let mut messages = Vec::new();
            while messages.len() < per_peer {
                if let Message::Binary(bytes) = ws.read().unwrap() {
                    messages.push(bytes.to_vec());
                }
            }
            peers.push(messages);
            ws.send(Message::text(r#"{"type":"media-peer","present":false}"#))
                .unwrap();
        }
        done_tx.send(peers).unwrap();
        // Keep the socket open until the host shuts the link down.
        while !matches!(ws.read(), Ok(Message::Close(_)) | Err(_)) {}
    });
    let connector: crate::wss_v4::Connector =
        Box::new(move || Ok(tungstenite::connect(url.as_str())?.0));
    let link = V4Link::spawn_sealed(connector, "", 6_000_000, 6_000_000, keys).unwrap();
    assert_eq!(link.is_sealed(), sealed);
    link.set_audio_enabled(true);
    let deadline = Instant::now() + Duration::from_secs(10);
    let wait_for = |peer_present: bool| {
        while link.stats().peer_present != peer_present {
            assert!(Instant::now() < deadline, "media peer notice timed out");
            thread::sleep(Duration::from_millis(5));
        }
    };
    for round in 0..2u32 {
        peer_tx.send(()).unwrap();
        wait_for(true);
        link.submit_audio(audio_frame());
        assert_eq!(
            link.submit(1, round + 1, 1, 90_000, true, false, &[0, 0, 1, 0x40]),
            V4Submit::Queued
        );
        if round == 0 {
            // The peer leaves once it has its messages; the next one joins the same socket.
            wait_for(false);
        }
    }
    let peers = done_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    link.shutdown();
    server.join().unwrap();
    peers
}

/// Sealed: each media peer gets an open record first, with a salt of its own, then records that
/// open back to the BPV4 and BPA1 messages. Unsealed: today's frames, no open record.
#[test]
fn the_media_socket_carries_an_open_record_then_sealed_records_or_plain_frames() {
    let (host, _scratch, label) = wire_after(true, &[&["control-aead-v1", CAP]]);
    assert_eq!(label, "sealed");
    let MediaWire::Sealed(keys) = host.media_wire() else {
        panic!("sealed")
    };
    let peers = media_messages(Some(keys));
    let viewer = viewer_keys();
    let mut seen = SeenSalts::new();
    // The wire shape is the contract's: an open record of the fixture's length whose clear
    // prefix is the fixture's (magic, type 0, counter 0), and records that start with the magic.
    let contract: serde_json::Value =
        serde_json::from_str(include_str!("../../../fixtures/relay-e2ee-contract.json")).unwrap();
    let hex = |text: &str| -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    };
    let contract_open = hex(contract["media"]["openRecordHex"].as_str().unwrap());
    let prefix_len = contract["media"]["prefixBytes"].as_u64().unwrap() as usize;
    for messages in &peers {
        assert_eq!(messages[0].len(), contract_open.len());
        assert_eq!(messages[0][..prefix_len], contract_open[..prefix_len]);
        assert!(messages[1..]
            .iter()
            .all(|record| record[..4] == contract_open[..4]));
        // The open record is the first binary message of the peer; the salt is new every time.
        let mut opener = MediaOpener::open_socket(&viewer, &messages[0], &mut seen)
            .expect("the first message is an open record with a fresh salt");
        let mut kinds = Vec::new();
        for record in &messages[1..] {
            let (kind, message) = opener.open(record).expect("the record opens in order");
            match kind {
                MediaKind::Video => {
                    let (header, payload) = decode_packet(&message).expect("a BPV4 message");
                    assert_eq!(payload, [0, 0, 1, 0x40]);
                    assert!(header.key);
                }
                MediaKind::Audio => {
                    assert_eq!(&message[..4], b"BPA1");
                    assert_eq!(message[28..], [0xfc, 0xff, 0xfe]);
                }
            }
            kinds.push(kind);
        }
        assert!(kinds.contains(&MediaKind::Video) && kinds.contains(&MediaKind::Audio));
    }

    // A viewer without the cap: the frames are today's, nothing else.
    let plain_peers = media_messages(None);
    for messages in &plain_peers {
        assert!(messages
            .iter()
            .all(|message| &message[..4] == b"BPV4" || &message[..4] == b"BPA1"));
    }
}
