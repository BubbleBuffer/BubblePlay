use super::super::batch::{Announce, Batch};
use super::super::dest::DropPoint;
use super::*;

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
            hold: None,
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
fn the_view_stays_still_until_the_pc_answers_the_drop_and_not_a_moment_longer() {
    // The PC checks the view the point was taken in when the first offer arrives, and the
    // offer leaves only after the files are read: a view that moved before that is stale.
    use super::super::dest::ViewHold;
    use std::sync::atomic::{AtomicBool, Ordering};
    run(async {
        let held = std::sync::Arc::new(AtomicBool::new(true));
        let mut engine = engine_with_drop(2);
        let flag = held.clone();
        engine.batches.get_mut("b").unwrap().hold =
            Some(ViewHold::new(move || flag.store(false, Ordering::SeqCst)));
        engine.next_upload().await;
        assert!(held.load(Ordering::SeqCst), "held while the offers are out");
        let tid = engine.up.as_ref().unwrap().tid;
        engine
            .on_upload_packet(packet(wire::ACCEPT, tid, &[]))
            .await;
        assert!(!held.load(Ordering::SeqCst), "let go at the first ACCEPT");
    });
    // A drop that ends before any answer lets go as well.
    let held = std::sync::Arc::new(AtomicBool::new(true));
    let flag = held.clone();
    drop(ViewHold::new(move || flag.store(false, Ordering::SeqCst)));
    assert!(!held.load(Ordering::SeqCst));
}

#[test]
fn a_drop_the_pc_cannot_take_is_sent_to_its_downloads_instead() {
    run(async {
        let mut engine = engine_with_drop(3);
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
