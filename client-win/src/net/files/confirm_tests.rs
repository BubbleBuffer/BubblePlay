//! The sealed `file-result` of an upload: a clear RESULT `ok` alone never delivers a sealed
//! upload, and the PC's sealed result decides.

use bp_device_key::phase2::CAP_FILE;
use serde_json::json;

use super::super::sealed::{Sealing, UpSeal};
use super::super::upload::{ActiveUp, UpJob};
use super::*;
use crate::model::files::{FileDirection, FilePurpose, FileState};
use crate::net::media_e2e::tests::Fixture;

const BATCH: &str = "0123456789abcdef0123456789abcdef";

/// A sealed upload whose DONE is out: the engine, its row, waiting for the PC's RESULT.
fn done_upload() -> (Engine, u64) {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut engine = Engine::new(Default::default(), tx);
    let seal = Fixture::load().session(&[CAP_FILE]).file_seal().expect("sealed");
    let row = engine
        .shared
        .add_row(FileDirection::Up, "a.txt".into(), 4, FilePurpose::Save);
    engine.shared.update(row, |row| row.state = FileState::Verifying);
    let sealing = UpSeal::with_salt(&seal, BATCH, 0, 4, [7; 32]).unwrap();
    engine.seal = Some(seal);
    engine.up = Some(ActiveUp {
        job: UpJob {
            row,
            path: "a.txt".into(),
            name: "a.txt".into(),
            size: 4,
            mime: String::new(),
            mtime_ms: 0,
            sha256: [0; 32],
            batch: BATCH.into(),
            index: 0,
        },
        tid: 1,
        pipelined: false,
        accepted: true,
        finishing: true,
        done_at: None,
        file: None,
        seq: 1,
        read: 4,
        sent: 0,
        acked: 0,
        hasher: None,
        sealing: Sealing::Sealed(Box::new(sealing)),
    });
    (engine, row)
}

fn row_of(engine: &Engine, row: u64) -> (FileState, Option<String>) {
    let rows = engine.shared.rows();
    let found = rows.iter().find(|r| r.id == row).expect("row");
    (found.state, found.error.clone())
}

fn clear_result_ok(engine: &mut Engine) {
    let packet = wire::Packet {
        kind: wire::RESULT,
        transfer_id: 1,
        seq: 0,
        payload: br#"{"ok":true}"#.to_vec(),
    };
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(engine.on_upload_packet(packet));
}

fn sealed_result(ok: bool) -> FileResult {
    let message = if ok {
        json!({"type":"file-result","protocol":3,"batchId":BATCH,"index":0,"ok":true})
    } else {
        json!({"type":"file-result","protocol":3,"batchId":BATCH,"index":0,"ok":false,"error":"hash-mismatch"})
    };
    parse_file_result(&message).expect("a valid file-result")
}

#[test]
fn a_clear_result_ok_alone_ends_not_confirmed_and_a_sealed_ok_delivers() {
    // A relay forges the clear RESULT: the row does not turn done, and ends as not confirmed.
    let (mut engine, row) = done_upload();
    clear_result_ok(&mut engine);
    assert_eq!(row_of(&engine, row).0, FileState::Verifying);
    engine.confirm_timers(Instant::now() + WAIT - Duration::from_secs(1));
    assert_eq!(row_of(&engine, row).0, FileState::Verifying, "still waiting");
    engine.confirm_timers(Instant::now() + WAIT + Duration::from_secs(1));
    assert_eq!(
        row_of(&engine, row),
        (FileState::Failed, Some("not-confirmed".to_owned()))
    );

    // The clear RESULT then a sealed ok, and a sealed ok then the clear RESULT, both deliver.
    for sealed_first in [false, true] {
        let (mut engine, row) = done_upload();
        if sealed_first {
            engine.on_file_result(sealed_result(true));
        } else {
            clear_result_ok(&mut engine);
            assert_eq!(row_of(&engine, row).0, FileState::Verifying);
            engine.on_file_result(sealed_result(true));
        }
        if sealed_first {
            clear_result_ok(&mut engine);
        }
        assert_eq!(row_of(&engine, row).0, FileState::Done, "sealed_first={sealed_first}");
        // A duplicate is ignored.
        engine.on_file_result(sealed_result(true));
        assert_eq!(row_of(&engine, row).0, FileState::Done);
    }

    // A sealed failure fails the row with its error, whatever the clear RESULT said.
    let (mut engine, row) = done_upload();
    clear_result_ok(&mut engine);
    engine.on_file_result(sealed_result(false));
    assert_eq!(
        row_of(&engine, row),
        (FileState::Failed, Some("hash-mismatch".to_owned()))
    );
}

#[test]
fn only_a_well_formed_file_result_for_this_protocol_parses() {
    let good = json!({"type":"file-result","protocol":3,"batchId":BATCH,"index":2,"ok":true});
    assert_eq!(
        parse_file_result(&good).map(|r| (r.key, r.verdict)),
        Some(((BATCH.to_owned(), 2), Ok(())))
    );
    let mut bad = Vec::new();
    for (key, value) in [
        ("protocol", json!(2)),
        ("batchId", json!("short")),
        ("index", json!(-1)),
        ("ok", json!("yes")),
        ("error", json!("x")),
        ("extra", json!(1)),
    ] {
        let mut message = good.clone();
        message[key] = value;
        bad.push(message);
    }
    for message in bad {
        assert_eq!(parse_file_result(&message), None, "{message}");
    }
}
