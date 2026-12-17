//! The sealed `file-result` of a download (`docs/architecture/relay-e2ee.md`, "File chunks"): a
//! clear RESULT `ok` alone never counts a sealed download as delivered.

use super::*;
use crate::dk_host::MediaWire;
use crate::file_control::SealedResult;

const OFFER: u32 = 5;
const ITEM: u32 = 3;
const TRANSFER: u32 = 9;

/// A sealed download that has sent its DONE and waits for the viewer's RESULT.
fn download_awaiting_result() -> (Session, Socket, Mutex<Shared>, PathBuf, String) {
    let (mut session, mut ws, _client, shared, dir) = native_test_session();
    let keys = sealed_files::keys();
    lock(&shared).wire.follow(MediaWire::Sealed(keys));
    let path = dir.join("served.bin");
    fs::write(&path, b"abc").unwrap();
    let offer_id = format!("{OFFER:032x}");
    {
        let mut state = lock(&shared);
        state.offer = Some(CurrentOffer {
            id: offer_id.clone(),
            source: "test",
            items: vec![OfferedFile {
                id: ITEM,
                path,
                name: "served.bin".into(),
                size: 3,
                mime: String::new(),
                mtime_ms: 0,
                sha256: digest(b"abc"),
            }],
        });
        state.auth.grant(&offer_id, &[ITEM], Instant::now());
    }
    let request = RequestPayload {
        offer_id: offer_id.clone(),
        id: ITEM,
    };
    session
        .requests
        .push_back((TRANSFER, request, Instant::now()));
    session.start_next_request(&mut ws, &shared).unwrap();
    let accept = ft::encode(&Packet {
        transfer_id: TRANSFER,
        seq: 0,
        body: Body::Accept,
    });
    session.on_packet(&mut ws, &accept, &shared).unwrap();
    session.pump_download(&mut ws, &shared).unwrap();
    (session, ws, shared, dir, offer_id)
}

fn clear_result_ok(session: &mut Session, ws: &mut Socket, shared: &Mutex<Shared>) {
    let result = ft::encode(&Packet {
        transfer_id: TRANSFER,
        seq: 0,
        body: Body::Result(ResultPayload {
            ok: true,
            error: None,
        }),
    });
    session.on_packet(ws, &result, shared).unwrap();
}

fn sealed_result(offer_id: &str, verdict: Result<(), String>) -> SealedResult {
    SealedResult {
        id: offer_id.into(),
        index: ITEM,
        verdict,
    }
}

#[test]
fn a_clear_result_ok_alone_is_not_confirmed_and_a_sealed_ok_confirms() {
    // A relay forges the clear RESULT: nothing is delivered, and 30 seconds later it is logged.
    let (mut session, mut ws, shared, dir, _) = download_awaiting_result();
    clear_result_ok(&mut session, &mut ws, &shared);
    assert_eq!(lock(&shared).stats.downloads_ok, 0);
    sealed::expire(
        &shared,
        Instant::now() + confirm::WAIT - Duration::from_secs(1),
    );
    assert_eq!(lock(&shared).stats.downloads_failed, 0, "still waiting");
    sealed::expire(
        &shared,
        Instant::now() + confirm::WAIT + Duration::from_secs(1),
    );
    let stats = lock(&shared).stats.clone();
    assert_eq!((stats.downloads_ok, stats.downloads_failed), (0, 1));
    fs::remove_dir_all(dir).unwrap();

    // The clear RESULT and a matching sealed ok, in either order, deliver it once.
    for sealed_first in [false, true] {
        let (mut session, mut ws, shared, dir, offer) = download_awaiting_result();
        if sealed_first {
            sealed::result_arrived(&shared, sealed_result(&offer, Ok(())));
        }
        clear_result_ok(&mut session, &mut ws, &shared);
        if !sealed_first {
            sealed::result_arrived(&shared, sealed_result(&offer, Ok(())));
        }
        sealed::result_arrived(&shared, sealed_result(&offer, Ok(())));
        assert_eq!(
            lock(&shared).stats.downloads_ok,
            1,
            "sealed_first={sealed_first}"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_sealed_failure_fails_the_download_whatever_the_clear_result_said() {
    let (mut session, mut ws, shared, dir, offer) = download_awaiting_result();
    clear_result_ok(&mut session, &mut ws, &shared);
    sealed::result_arrived(&shared, sealed_result(&offer, Err("hash-mismatch".into())));
    let stats = lock(&shared).stats.clone();
    assert_eq!((stats.downloads_ok, stats.downloads_failed), (0, 1));
    fs::remove_dir_all(dir).unwrap();
}
