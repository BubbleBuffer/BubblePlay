use super::super::batch::{Announce, Batch};
use super::super::dest::DropPoint;
use super::*;
use crate::model::files::FileAction;
use serde_json::{json, Value};

fn engine_with_drop(count: usize) -> Engine {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut engine = Engine::new(Default::default(), tx);
    let dest = Dest::Drop(DropPoint {
        x: 10,
        y: 20,
        generation: 1,
        viewport_revision: 1,
    });
    let files = (0..count)
        .map(|index| wire::Announced {
            name: format!("f{index}.txt"),
            size: 4,
            mime: String::new(),
            mtime_ms: 0,
            sha256: [0; 32],
        })
        .collect();
    engine.batches.insert(
        "b".into(),
        Batch {
            files,
            dest,
            announce: Announce::Acked,
            deadline: None,
            retry_at: None,
            retried: false,
            cancel_sent: false,
        },
    );
    for index in 0..count {
        let path =
            std::env::temp_dir().join(format!("bp-drop-test-{}-{index}", std::process::id()));
        std::fs::write(&path, b"data").unwrap();
        engine.ups.push_back(UpJob {
            row: index as u64 + 1,
            path,
            name: format!("f{index}.txt"),
            size: 4,
            mime: String::new(),
            mtime_ms: 0,
            sha256: [0; 32],
            batch: "b".into(),
            index,
        });
    }
    engine
}

fn packet(kind: u8, transfer_id: u32, payload: &[u8]) -> wire::Packet {
    wire::Packet {
        kind,
        transfer_id,
        seq: 0,
        payload: payload.to_vec(),
    }
}

fn run<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn a_drop_offers_every_file_and_sends_content_only_after_all_are_accepted() {
    // The PC starts the drop once it holds the whole set; content sent before that is lost.
    run(async {
        let mut engine = engine_with_drop(3);
        engine.next_upload().await;
        assert!(engine.ups.is_empty(), "all three offers go out at once");
        assert_eq!(engine.offered.len(), 2);
        let tids: Vec<u32> = std::iter::once(engine.up.as_ref().unwrap().tid)
            .chain(engine.offered.iter().map(|active| active.tid))
            .collect();
        for tid in &tids[..2] {
            engine
                .on_upload_packet(packet(wire::ACCEPT, *tid, &[]))
                .await;
            assert!(
                !engine.up.as_ref().unwrap().accepted,
                "content waits for the last ACCEPT"
            );
        }
        engine
            .on_upload_packet(packet(wire::ACCEPT, tids[2], &[]))
            .await;
        // The last ACCEPT opens the gate (the test has no socket, so the content itself
        // cannot go out).
        assert_eq!(engine.accepts_due, 0);
    });
}

#[test]
fn a_drop_the_pc_cannot_take_is_sent_to_its_downloads_instead() {
    run(async {
        let mut engine = engine_with_drop(3);
        // The rows of the drop, which the card follows.
        engine.shared.lock().drop_rows = vec![1, 2, 3];
        engine.next_upload().await;
        let first = engine.up.as_ref().unwrap().tid;
        engine
            .on_upload_packet(packet(
                wire::CANCEL,
                first,
                b"{\"reason\":\"drop-unavailable\"}",
            ))
            .await;
        assert_eq!(
            engine.shared.rows().len(),
            3,
            "a Downloads row for each file of the drop"
        );
        let saved = engine.shared.lock().drop_saved.clone();
        assert_eq!(saved.len(), 3, "the card follows the Downloads rows");
        assert!(engine
            .shared
            .rows()
            .iter()
            .all(|row| saved.contains(&row.id)));
        // What the user stopped, or what is too large for any spot, is not sent anywhere.
        let mut engine = engine_with_drop(2);
        engine.next_upload().await;
        let first = engine.up.as_ref().unwrap().tid;
        engine
            .on_upload_packet(packet(
                wire::CANCEL,
                first,
                b"{\"reason\":\"drop-cancelled\"}",
            ))
            .await;
        assert!(engine.shared.rows().is_empty());
    });
}

#[test]
fn one_cancelled_file_ends_the_whole_drop_instead_of_leaving_part_of_it() {
    run(async {
        let mut engine = engine_with_drop(3);
        engine.next_upload().await;
        let queued = engine.offered[1].tid;
        engine
            .on_upload_packet(packet(
                wire::CANCEL,
                queued,
                b"{\"reason\":\"drop-timeout\"}",
            ))
            .await;
        assert!(engine.up.is_none() && engine.offered.is_empty() && engine.settling.is_empty());
        assert!(engine.batches.is_empty());
    });
}

#[test]
fn a_pc_that_stops_answering_ends_every_row_of_the_drop_with_an_error() {
    run(async {
        let mut engine = engine_with_drop(3);
        for job in engine.ups.iter_mut() {
            job.row = engine.shared.add_row(
                FileDirection::Up,
                job.name.clone(),
                job.size,
                FilePurpose::Drop,
            );
        }
        engine.next_upload().await;
        engine.host_went_silent();
        let rows = engine.shared.rows();
        assert_eq!(rows.len(), 3);
        assert!(rows
            .iter()
            .all(|row| row.error.as_deref() == Some("timeout")));
        assert!(engine.up.is_none() && engine.offered.is_empty() && engine.settling.is_empty());
        assert!(engine.batches.is_empty());
    });
}

#[test]
fn a_new_upload_ends_a_drop_the_pc_has_held_unanswered_and_says_why() {
    run(async {
        let mut engine = engine_with_drop(1);
        let row = engine
            .shared
            .add_row(FileDirection::Up, "f0.txt".into(), 4, FilePurpose::Drop);
        engine.ups[0].row = row;
        engine.next_upload().await;
        let mut next = engine_with_drop(1).ups.pop_front().unwrap();
        next.batch = "next".into();
        engine.ups.push_back(next);
        {
            let active = engine.up.as_mut().unwrap();
            active.finishing = true;
            active.done_at = Some(Instant::now());
        }
        // The PC is still within its first seconds: a normal drop is left alone.
        assert!(!engine.supersede_waiting_drop(Instant::now()).await);
        assert!(engine.up.is_some());
        // Explorer has been asking its question for a while: the new work ends the old drop.
        let later = Instant::now() + WAITING_DROP;
        assert!(engine.supersede_waiting_drop(later).await);
        assert!(engine.up.is_none());
        assert_eq!(engine.ups.len(), 1, "the new upload stays queued");
        assert_eq!(
            engine.shared.rows()[0].error.as_deref(),
            Some("drop-superseded")
        );
    });
}

#[test]
fn a_batch_of_more_than_64_files_is_announced_in_parts() {
    let files = |count| -> Vec<wire::Announced> {
        (0..count)
            .map(|index| wire::Announced {
                name: format!("f{index}.txt"),
                size: 4,
                mime: String::new(),
                mtime_ms: 0,
                sha256: [0; 32],
            })
            .collect()
    };
    let parts: Vec<Value> = wire::batch_messages("id", Dest::Paste, &files(130))
        .iter()
        .map(|text| serde_json::from_str(text).unwrap())
        .collect();
    let lengths: Vec<usize> = parts
        .iter()
        .map(|part| part["files"].as_array().unwrap().len())
        .collect();
    assert_eq!(lengths, [64, 64, 2]);
    let froms: Vec<u64> = parts
        .iter()
        .map(|part| part["from"].as_u64().unwrap())
        .collect();
    assert_eq!(froms, [0, 64, 128]);
    for part in &parts {
        assert_eq!(part["batchId"], "id");
        assert_eq!(part["purpose"], "paste");
        assert_eq!(part["total"], 130);
        assert!(part.get("drop").is_none());
    }

    let whole = wire::batch_messages("id", Dest::Save, &files(64));
    assert_eq!(whole.len(), 1);
    let message: Value = serde_json::from_str(&whole[0]).unwrap();
    assert_eq!(message["files"].as_array().unwrap().len(), 64);
    assert!(message.get("from").is_none() && message.get("total").is_none());
}

#[test]
fn offer_more_appends_only_the_next_part_of_the_current_offer() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../fixtures/file-transfer-contract.json"
    ))
    .unwrap();
    for case in fixture["signaling"]["fileOfferMore"]["cases"]
        .as_array()
        .unwrap()
    {
        let message: Value = serde_json::from_str(case["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            wire::parse_offer_more(&message).is_some(),
            case["accepted"].as_bool().unwrap(),
            "{}",
            case["text"]
        );
    }

    let item = |id: u32| {
        json!({
            "id": id, "name": format!("f{id}.txt"), "size": 1, "mime": "", "mtimeMs": 0,
            "sha256": "0".repeat(64),
        })
    };
    let items =
        |range: std::ops::Range<u32>| -> Value { range.map(&item).collect::<Vec<_>>().into() };
    let offer_id = "0123456789abcdef0123456789abcdef";
    let hub = crate::net::FileHub::default();
    hub.on_offer(&json!({
        "type": "file-offer", "protocol": 3, "offerId": offer_id, "source": "clipboard",
        "items": items(0..64),
    }));
    assert_eq!(hub.view(false).offer.unwrap().count, 64);
    let more = |from: u32, range: std::ops::Range<u32>| {
        json!({
            "type": "file-offer-more", "protocol": 3, "offerId": offer_id,
            "from": from, "items": items(range),
        })
    };
    // A wrong `from` or another offer id is ignored.
    hub.on_offer_more(&more(63, 64..128));
    hub.on_offer_more(&json!({
        "type": "file-offer-more", "protocol": 3,
        "offerId": "ffffffffffffffffffffffffffffffff",
        "from": 64, "items": items(64..128),
    }));
    assert_eq!(hub.view(false).offer.unwrap().count, 64);
    hub.on_offer_more(&more(64, 64..128));
    hub.on_offer_more(&more(128, 128..130));
    assert_eq!(hub.view(false).offer.unwrap().count, 130);
    // Appending does not bring back an offer the person dismissed.
    hub.act(FileAction::DismissOffer);
    hub.on_offer_more(&more(130, 130..131));
    assert!(hub.view(false).offer.is_none());
}
