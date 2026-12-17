//! File transfers sealed end to end (`docs/architecture/relay-e2ee.md`, "File chunks"): the
//! contract fixture's chunks open, every refusal ends the transfer with one plain error, and a
//! transfer that stops early leaves nothing under the final name.

use super::*;
use crate::dk_host::MediaWire;
use crate::file_control::file_result_message;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use bp_device_key::phase2::{
    E2eDirection, E2eKeys, EphemeralSecret, FileOpener, FileSealer, SeenSalts, FILE_CHUNK,
};
use serde_json::Value;

const SIZE: usize = 70_000;
const CONTRACT: &str = include_str!("../../../../fixtures/relay-e2ee-contract.json");
const HANDSHAKE: &str = include_str!("../../../../fixtures/device-keys-contract.json");

fn hex32(text: &str) -> [u8; 32] {
    std::array::from_fn(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The viewer's root keys of the fixture handshake, as the viewer derives them.
pub(super) fn keys() -> Arc<E2eKeys> {
    let f: Value = serde_json::from_str(HANDSHAKE).unwrap();
    let h = &f["handshake"];
    let secret =
        EphemeralSecret::from_bytes(hex32(h["viewer"]["ephemeralPrivateHex"].as_str().unwrap()));
    let pc: [u8; 32] = URL_SAFE_NO_PAD
        .decode(h["pc"]["ephemeral"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let shared = secret.diffie_hellman(&pc).unwrap();
    Arc::new(E2eKeys::derive(&shared, &hex32(h["transcriptHashHex"].as_str().unwrap())).unwrap())
}

fn content(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

fn header(tid: u32, seq: u32) -> [u8; ft::HEADER_BYTES] {
    ft::encode(&Packet {
        transfer_id: tid,
        seq,
        body: Body::Data(&[0]),
    })[..ft::HEADER_BYTES]
        .try_into()
        .unwrap()
}

/// The sealed DATA payloads of the viewer's upload of file `index` of `batch`.
fn upload_chunks(
    keys: &E2eKeys,
    batch: &str,
    index: u64,
    salt: [u8; 32],
    tid: u32,
) -> Vec<Vec<u8>> {
    let mut sealer = FileSealer::new(
        keys,
        E2eDirection::ViewerToPc,
        batch,
        index,
        SIZE as u64,
        salt,
    )
    .unwrap();
    let bytes = content(SIZE);
    (0..sealer.chunk_count() as usize)
        .map(|seq| {
            let to = ((seq + 1) * FILE_CHUNK).min(SIZE);
            sealer
                .seal_chunk(header(tid, seq as u32), &bytes[seq * FILE_CHUNK..to])
                .unwrap()
        })
        .collect()
}

fn data(tid: u32, seq: u32, payload: &[u8]) -> Vec<u8> {
    ft::encode(&Packet {
        transfer_id: tid,
        seq,
        body: Body::Data(payload),
    })
}

fn done(tid: u32) -> Vec<u8> {
    ft::encode(&Packet {
        transfer_id: tid,
        seq: 0,
        body: Body::Done([0; 32]),
    })
}

fn batch_meta(batch: &str, index: u32) -> OfferMeta {
    OfferMeta {
        batch_id: batch.into(),
        batch_index: index,
        batch_count: 2,
        ..meta(
            if index == 0 { "a.bin" } else { "report.bin" },
            if index == 0 { 3 } else { SIZE as u64 },
        )
    }
}

/// A batch of two files, the second being the one of the contract fixture.
fn announce_batch(shared: &Mutex<Shared>, batch: &str) {
    announce(
        shared,
        &[batch_meta(batch, 0), batch_meta(batch, 1)],
        digest(&content(SIZE)),
    );
}

/// The placeholder OFFER a sealed upload sends.
fn placeholder_offer(tid: u32, batch: &str, index: u32) -> Vec<u8> {
    offer_packet(tid, &sealed::placeholder(&batch_meta(batch, index)))
}

/// How the transfer ended as the viewer sees it: `ok`, or the error of its CANCEL or RESULT.
fn ending(client: &mut WebSocket<TcpStream>) -> String {
    loop {
        match ft::decode(&read_packet(client)).unwrap().body {
            Body::Cancel(cancel) => return cancel.reason,
            Body::Result(result) => return result.error.unwrap_or_else(|| "ok".into()),
            _ => {}
        }
    }
}

fn session_with(
    wire: MediaWire,
) -> (
    Session,
    Socket,
    WebSocket<TcpStream>,
    Mutex<Shared>,
    PathBuf,
) {
    let (session, ws, client, shared, dir) = native_test_session();
    lock(&shared).wire.follow(wire);
    (session, ws, client, shared, dir)
}

struct Contract {
    batch: String,
    tid: u32,
    salt: [u8; 32],
    keys: Arc<E2eKeys>,
    good: Vec<Vec<u8>>,
}

fn contract() -> Contract {
    let contract: Value = serde_json::from_str(CONTRACT).unwrap();
    let file = &contract["file"];
    let batch = file["batchId"].as_str().unwrap().to_string();
    let tid = file["transferId"].as_u64().unwrap() as u32;
    let salt = hex32(file["saltHex"].as_str().unwrap());
    let keys = keys();
    let good = upload_chunks(&keys, &batch, 1, salt, tid);
    for (seq, expected) in file["chunks"].as_array().unwrap().iter().enumerate() {
        let packet = data(tid, seq as u32, &good[seq]);
        assert_eq!(
            hex(&packet[..ft::HEADER_BYTES]),
            expected["headerHex"].as_str().unwrap()
        );
        assert_eq!(
            good[seq].len() as u64,
            expected["payloadLength"].as_u64().unwrap()
        );
        assert_eq!(
            hex(&digest(&good[seq])),
            expected["payloadSha256Hex"].as_str().unwrap()
        );
    }
    Contract {
        batch,
        tid,
        salt,
        keys,
        good,
    }
}

type Case = (&'static str, Vec<Vec<u8>>, &'static str);

fn refusal_cases(c: &Contract) -> Vec<Case> {
    let Contract {
        batch, tid, good, ..
    } = c;
    let (batch, tid) = (batch.as_str(), *tid);
    let mut flipped = good.clone();
    *flipped[1].last_mut().unwrap() ^= 1;
    let plain = content(SIZE)[..65_536].to_vec();
    vec![
        (
            "opens",
            vec![
                placeholder_offer(tid, batch, 1),
                data(tid, 0, &good[0]),
                data(tid, 1, &good[1]),
                done(tid),
            ],
            "ok",
        ),
        (
            "tampered",
            vec![
                placeholder_offer(tid, batch, 1),
                data(tid, 0, &good[0]),
                data(tid, 1, &flipped[1]),
            ],
            "e2ee-open",
        ),
        (
            "replayed",
            vec![
                placeholder_offer(tid, batch, 1),
                data(tid, 0, &good[0]),
                data(tid, 0, &good[0]),
            ],
            "e2ee-counter",
        ),
        (
            "reordered",
            vec![placeholder_offer(tid, batch, 1), data(tid, 1, &good[1])],
            "e2ee-counter",
        ),
        (
            "plain-when-agreed",
            vec![placeholder_offer(tid, batch, 1), data(tid, 0, &plain)],
            "e2ee-open",
        ),
        (
            "file-swapped",
            vec![placeholder_offer(tid, batch, 0), data(tid, 0, &good[0])],
            "e2ee-open",
        ),
        (
            "file-truncated",
            vec![
                placeholder_offer(tid, batch, 1),
                data(tid, 0, &good[0]),
                done(tid),
            ],
            "e2ee-incomplete",
        ),
        (
            "plain-offer-when-agreed",
            vec![offer_packet(tid, &batch_meta(batch, 1))],
            "unannounced",
        ),
    ]
}

#[test]
fn sealed_uploads_open_and_every_refusal_ends_the_transfer() {
    let contract = contract();
    let (batch, keys) = (contract.batch.as_str(), &contract.keys);
    let cases = refusal_cases(&contract);
    for (name, packets, want) in cases {
        let (mut session, mut ws, mut client, shared, dir) =
            session_with(MediaWire::Sealed(keys.clone()));
        announce_batch(&shared, batch);
        for packet in &packets {
            session.on_packet(&mut ws, packet, &shared).unwrap();
        }
        assert_eq!(ending(&mut client), want, "{name}");
        let saved = fs::read(dir.join("report.bin")).ok();
        if want == "ok" {
            assert_eq!(saved, Some(content(SIZE)), "{name}");
            // The viewer hears its sealed result as well, over the sealed control channel.
            let told = lock(&shared).outbox.signals.clone();
            assert_eq!(told, [file_result_message(batch, 1, None)], "{name}");
        } else {
            assert_eq!(
                fs::read_dir(&dir).unwrap().count(),
                0,
                "{name}: nothing is kept"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_reused_salt_and_a_missing_caps_exchange_are_refused() {
    let Contract {
        batch,
        tid,
        salt,
        keys,
        good,
    } = contract();
    let batch = batch.as_str();
    // A salt used before, in this session's file channel or on a media socket, is refused.
    for (name, on_media_socket) in [
        ("file-salt-reused", false),
        ("salt-reused-across-channels", true),
    ] {
        let (mut session, mut ws, mut client, shared, dir) =
            session_with(MediaWire::Sealed(keys.clone()));
        let second = format!("{:032x}", 2);
        announce_batch(&shared, batch);
        announce_batch(&shared, &second);
        if on_media_socket {
            match &lock(&shared).wire {
                sealed::Wire::Sealed(sealed) => sealed.seen.lock().unwrap().admit(&salt).unwrap(),
                _ => panic!("sealed"),
            }
        } else {
            for packet in [
                placeholder_offer(tid, batch, 1),
                data(tid, 0, &good[0]),
                data(tid, 1, &good[1]),
                done(tid),
            ] {
                session.on_packet(&mut ws, &packet, &shared).unwrap();
            }
            assert_eq!(ending(&mut client), "ok", "{name}");
        }
        let (next_batch, next_tid) = if on_media_socket {
            (batch, tid)
        } else {
            (second.as_str(), tid + 1)
        };
        let again = upload_chunks(&keys, next_batch, 1, salt, next_tid);
        session
            .on_packet(
                &mut ws,
                &placeholder_offer(next_tid, next_batch, 1),
                &shared,
            )
            .unwrap();
        session
            .on_packet(&mut ws, &data(next_tid, 0, &again[0]), &shared)
            .unwrap();
        assert_eq!(ending(&mut client), "e2ee-salt", "{name}");
        fs::remove_dir_all(dir).unwrap();
    }

    // Nothing is accepted before the viewer's caps are in.
    let (mut session, mut ws, mut client, shared, dir) = session_with(MediaWire::NotReady);
    announce_batch(&shared, batch);
    session
        .on_packet(&mut ws, &placeholder_offer(tid, batch, 1), &shared)
        .unwrap();
    assert_eq!(ending(&mut client), "unannounced");
    assert!(session.receiving.is_none());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_upload_that_stops_early_leaves_nothing_under_the_final_name() {
    let contract: Value = serde_json::from_str(CONTRACT).unwrap();
    let batch = contract["file"]["batchId"].as_str().unwrap();
    let salt = hex32(contract["file"]["saltHex"].as_str().unwrap());
    let keys = keys();
    let good = upload_chunks(&keys, batch, 1, salt, 7);
    let (mut session, mut ws, _client, shared, dir) = session_with(MediaWire::Sealed(keys));
    announce_batch(&shared, batch);
    session
        .on_packet(&mut ws, &placeholder_offer(7, batch, 1), &shared)
        .unwrap();
    session
        .on_packet(&mut ws, &data(7, 0, &good[0]), &shared)
        .unwrap();
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "the partial file");
    session.abort_all("socket-closed");
    assert_eq!(
        fs::read_dir(&dir).unwrap().count(),
        0,
        "socket closed before DONE"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_viewer_without_the_cap_still_uploads_plain() {
    let (mut session, mut ws, mut client, shared, dir) = session_with(MediaWire::Plain);
    announce(&shared, &[meta("plain.bin", 3)], digest(b"abc"));
    for packet in [
        offer_packet(5, &meta("plain.bin", 3)),
        data(5, 0, b"abc"),
        ft::encode(&Packet {
            transfer_id: 5,
            seq: 0,
            body: Body::Done(digest(b"abc")),
        }),
    ] {
        session.on_packet(&mut ws, &packet, &shared).unwrap();
    }
    assert_eq!(ending(&mut client), "ok");
    assert_eq!(fs::read(dir.join("plain.bin")).unwrap(), b"abc");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_sealed_download_sends_a_placeholder_offer_sealed_chunks_and_a_zero_done() {
    let (mut session, mut ws, mut client, shared, dir) = native_test_session();
    let keys = keys();
    lock(&shared).wire.follow(MediaWire::Sealed(keys.clone()));
    let path = dir.join("served.bin");
    fs::write(&path, content(SIZE)).unwrap();
    let offer_id = format!("{:032x}", 5);
    {
        let mut state = lock(&shared);
        state.offer = Some(CurrentOffer {
            id: offer_id.clone(),
            source: "test",
            items: vec![OfferedFile {
                id: 3,
                path,
                name: "served.bin".into(),
                size: SIZE as u64,
                mime: String::new(),
                mtime_ms: 0,
                sha256: digest(&content(SIZE)),
            }],
        });
        state.auth.grant(&offer_id, &[3], Instant::now());
    }
    session.requests.push_back((
        9,
        RequestPayload {
            offer_id: offer_id.clone(),
            id: 3,
        },
        Instant::now(),
    ));
    session.start_next_request(&mut ws, &shared).unwrap();
    match ft::decode(&read_packet(&mut client)).unwrap().body {
        Body::Offer(offer) => {
            assert_eq!(offer, sealed::placeholder(&offer));
            assert_eq!(offer.batch_id, offer_id);
        }
        other => panic!("unexpected {other:?}"),
    }
    let accept = ft::encode(&Packet {
        transfer_id: 9,
        seq: 0,
        body: Body::Accept,
    });
    session.on_packet(&mut ws, &accept, &shared).unwrap();
    assert!(session.pump_download(&mut ws, &shared).unwrap());
    let mut opener =
        FileOpener::new(&keys, E2eDirection::PcToViewer, &offer_id, 3, SIZE as u64).unwrap();
    let mut seen = SeenSalts::new();
    let mut got = Vec::new();
    loop {
        let bytes = read_packet(&mut client);
        match ft::decode(&bytes).unwrap().body {
            Body::Data(payload) => {
                let head: [u8; ft::HEADER_BYTES] = bytes[..ft::HEADER_BYTES].try_into().unwrap();
                got.extend(opener.open_chunk(head, payload, &mut seen).unwrap());
            }
            Body::Done(hash) => {
                assert_eq!(hash, [0; 32]);
                break;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    opener.finish().unwrap();
    assert_eq!(got, content(SIZE));
    fs::remove_dir_all(dir).unwrap();
}
