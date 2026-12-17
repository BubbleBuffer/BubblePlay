//! Downloads through the engine: sealed end to end, plain with an old host, and cut off.

use bp_device_key::phase2::{E2eDirection, FileSealer, CAP_FILE, FILE_CHUNK};

use super::super::hash::Sha256;
use super::*;
use crate::model::files::{FileDirection, FilePurpose};
use crate::net::media_e2e::tests::Fixture;

const OFFER: &str = "0123456789abcdef0123456789abcdef";
const SIZE: usize = 100_000;

fn run<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

fn content() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

fn packet(kind: u8, tid: u32, seq: u32, payload: Vec<u8>) -> wire::Packet {
    wire::Packet {
        kind,
        transfer_id: tid,
        seq,
        payload,
    }
}

fn offer(meta: &wire::Meta) -> Vec<u8> {
    meta.to_json().to_string().into_bytes()
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new().unwrap();
    assert!(hasher.update(bytes));
    hasher.finish().unwrap()
}

/// What the PC sends for the file as sealed chunks.
fn sealed_chunks(engine: &Engine, item: u32, tid: u32, salt: u8) -> Vec<Vec<u8>> {
    let seal = engine.seal.as_ref().unwrap();
    let mut sealer = FileSealer::new(
        &seal.keys,
        E2eDirection::PcToViewer,
        OFFER,
        u64::from(item),
        SIZE as u64,
        [salt; 32],
    )
    .unwrap();
    let bytes = content();
    (0..sealer.chunk_count() as usize)
        .map(|seq| {
            let head = wire::encode(wire::DATA, tid, seq as u32, &[]);
            let to = ((seq + 1) * FILE_CHUNK).min(SIZE);
            sealer
                .seal_chunk(head.try_into().unwrap(), &bytes[seq * FILE_CHUNK..to])
                .unwrap()
        })
        .collect()
}

fn start(engine: &mut Engine, id: u32, name: &str) -> u32 {
    let row = engine
        .shared
        .add_row(FileDirection::Down, name.into(), SIZE as u64, FilePurpose::Save);
    let item = wire::Item {
        id,
        name: name.into(),
        size: SIZE as u64,
        sha256: wire::hex(&digest(&content())),
    };
    run(engine.start_download(DownJob {
        row,
        offer_id: OFFER.into(),
        item,
    }));
    engine.down.as_ref().unwrap().tid
}

fn real_meta(name: &str, index: u64) -> wire::Meta {
    wire::Meta {
        name: name.into(),
        size: SIZE as u64,
        mime: String::new(),
        mtime_ms: 0,
        purpose: "save".into(),
        batch_id: OFFER.into(),
        batch_index: index,
        batch_count: 2,
        drop: None,
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bp-dl-{}-{name}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    TEST_DIR.with(|slot| *slot.borrow_mut() = Some(dir.clone()));
    dir
}

fn engine() -> Engine {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    Engine::new(Default::default(), tx)
}

#[test]
fn a_sealed_download_is_saved_and_a_cut_off_one_leaves_nothing() {
    let dir = scratch("sealed");
    let mut engine = engine();
    engine.seal = Fixture::load().session(&[CAP_FILE]).file_seal();

    // A whole sealed file is saved under its name: the OFFER is a placeholder, DONE is zeros.
    let tid = start(&mut engine, 1, "whole.bin");
    let chunks = sealed_chunks(&engine, 1, tid, 1);
    run(async {
        let placeholder = sealed::placeholder(&real_meta("whole.bin", 0));
        engine
            .on_download_packet(packet(wire::OFFER, tid, 0, offer(&placeholder)))
            .await;
        for (seq, payload) in chunks.into_iter().enumerate() {
            engine
                .on_download_packet(packet(wire::DATA, tid, seq as u32, payload))
                .await;
        }
        engine
            .on_download_packet(packet(wire::DONE, tid, 0, vec![0; 32]))
            .await;
    });
    assert_eq!(std::fs::read(dir.join("whole.bin")).unwrap(), content());
    // Only the final file remains: the temporary one is gone.
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

    // DONE after the first chunk: the file is not complete, and nothing is left behind.
    let tid = start(&mut engine, 2, "cut.bin");
    let first = sealed_chunks(&engine, 2, tid, 2).remove(0);
    run(async {
        let placeholder = sealed::placeholder(&real_meta("cut.bin", 1));
        engine
            .on_download_packet(packet(wire::OFFER, tid, 0, offer(&placeholder)))
            .await;
        engine
            .on_download_packet(packet(wire::DATA, tid, 0, first))
            .await;
        engine
            .on_download_packet(packet(wire::DONE, tid, 0, vec![0; 32]))
            .await;
    });
    let left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("cut"))
        .collect();
    assert!(left.is_empty(), "left behind: {left:?}");
    assert!(!dir.join("cut.bin").exists(), "not even an empty file");
    let rows = engine.shared.rows();
    assert_eq!(rows[1].state, FileState::Failed);
    drop(std::fs::remove_dir_all(dir));
}

#[test]
fn a_host_without_the_cap_still_sends_plain_files() {
    let dir = scratch("plain");
    let mut engine = engine();
    engine.seal = Fixture::load().session(&[]).file_seal();
    assert!(engine.seal.is_none());
    let tid = start(&mut engine, 1, "plain.bin");
    run(async {
        engine
            .on_download_packet(packet(wire::OFFER, tid, 0, offer(&real_meta("plain.bin", 0))))
            .await;
        for (seq, chunk) in content().chunks(wire::MAX_CHUNK).enumerate() {
            engine
                .on_download_packet(packet(wire::DATA, tid, seq as u32, chunk.to_vec()))
                .await;
        }
        engine
            .on_download_packet(packet(wire::DONE, tid, 0, digest(&content()).to_vec()))
            .await;
    });
    assert_eq!(std::fs::read(dir.join("plain.bin")).unwrap(), content());
    drop(std::fs::remove_dir_all(dir));
}
