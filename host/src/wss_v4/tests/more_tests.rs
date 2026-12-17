use super::*;

#[test]
fn viewer_departed_and_stale_closes_are_expected() {
    let close = |code, reason: &str| RelayClose {
        code,
        reason: reason.to_owned(),
    };
    assert!(close_is_expected(&close(1001, "viewer departed"), true));
    assert!(close_is_expected(&close(1001, "stale epoch"), true));
    assert!(close_is_expected(&close(1008, ""), false));
    assert!(!close_is_expected(&close(1008, "bad hello"), true));
    assert!(!close_is_expected(&close(1011, ""), true));
}

#[test]
fn close_verdict_ends_only_retired_epochs_and_repeated_refusals() {
    let close = |code, reason: &str| RelayClose {
        code,
        reason: reason.to_owned(),
    };
    // Network errors and closes after acceptance keep reconnecting.
    assert_eq!(close_verdict(None, false, true, 9), CloseVerdict::Retry);
    assert_eq!(
        close_verdict(Some(&close(1001, "")), true, true, 0),
        CloseVerdict::Retry
    );
    // Refusals of the active epoch retry until the limit.
    assert_eq!(
        close_verdict(Some(&close(1008, "")), false, true, 1),
        CloseVerdict::Retry
    );
    assert_eq!(
        close_verdict(Some(&close(1008, "")), false, true, MEDIA_REFUSAL_LIMIT - 1),
        CloseVerdict::Retry
    );
    assert_eq!(
        close_verdict(Some(&close(1008, "")), false, true, MEDIA_REFUSAL_LIMIT),
        CloseVerdict::Refused
    );
    // A stale or retired epoch never reconnects.
    assert_eq!(
        close_verdict(Some(&close(1001, "stale epoch")), true, true, 0),
        CloseVerdict::Retired
    );
    assert_eq!(
        close_verdict(Some(&close(1008, "")), false, false, 1),
        CloseVerdict::Retired
    );
    assert_eq!(
        close_verdict(Some(&close(1001, "")), true, false, 0),
        CloseVerdict::Retired
    );
}

/// The 2026-10-25 loop: a relay refusing a retired epoch's socket must not
/// be reconnected every 250 ms.
#[test]
fn a_relay_refusal_of_a_retired_epoch_ends_the_link_after_one_connect() {
    for (code, reason, retire) in [(1008u16, "", true), (1001, "stale epoch", false)] {
        let (gate_tx, gate_rx) = mpsc::channel();
        let (url, done, server) = refusing_relay(code, reason, Some(gate_rx));
        let ended = Arc::new(AtomicBool::new(false));
        let started = Instant::now();
        let link = V4Link::spawn_for_epoch(
            flagged_connector(url, ended.clone()),
            "0123456789abcdef0123456789abcdef",
            6_000_000,
            6_000_000,
        )
        .unwrap();
        if retire {
            link.retire_epoch();
        }
        gate_tx.send(()).unwrap();
        assert!(wait_for_flag(&ended), "link kept reconnecting");
        assert!(started.elapsed() < Duration::from_secs(2));
        // Linger past the minimum backoff so a reconnect would be seen.
        thread::sleep(RECONNECT_BACKOFF_MIN * 2);
        done.store(true, Ordering::Release);
        assert_eq!(server.join().unwrap().len(), 1, "close {code} {reason:?}");
        assert_eq!(
            link.take_events().link_end,
            Some(V4LinkEnd::Retired {
                code,
                reason: reason.to_owned()
            })
        );
        assert!(!link.stats().connected);
        // A self-ended link backpressures; it never reports Stopped.
        assert_eq!(link.reserve(true), V4Reserve::Backpressured);
        link.shutdown();
    }
}

#[test]
fn repeated_refusals_of_the_active_epoch_back_off_and_end_the_link() {
    let (url, done, server) = refusing_relay(1008, "", None);
    let ended = Arc::new(AtomicBool::new(false));
    let link = V4Link::spawn_for_epoch(
        flagged_connector(url, ended.clone()),
        "0123456789abcdef0123456789abcdef",
        6_000_000,
        6_000_000,
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !ended.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "link never gave up");
        thread::sleep(Duration::from_millis(10));
    }
    done.store(true, Ordering::Release);
    let accepts = server.join().unwrap();
    assert_eq!(accepts.len(), MEDIA_REFUSAL_LIMIT as usize);
    let gaps: Vec<Duration> = accepts.windows(2).map(|pair| pair[1] - pair[0]).collect();
    // A connect the relay refuses never resets the backoff.
    for (gap, expected_ms) in gaps.iter().zip([250u64, 500, 1_000, 2_000]) {
        assert!(
            *gap >= Duration::from_millis(expected_ms - 20),
            "gaps {gaps:?}"
        );
    }
    assert_eq!(
        link.take_events().link_end,
        Some(V4LinkEnd::Refused {
            code: 1008,
            reason: String::new(),
            refusals: MEDIA_REFUSAL_LIMIT
        })
    );
    link.shutdown();
}

#[test]
fn worker_budget_refuses_when_full_and_frees_on_release() {
    static LIVE: AtomicUsize = AtomicUsize::new(0);
    let first = claim_worker_slot(&LIVE, 2).expect("first slot");
    let second = claim_worker_slot(&LIVE, 2).expect("second slot");
    assert!(
        claim_worker_slot(&LIVE, 2).is_err(),
        "budget must refuse a third worker"
    );
    drop(first);
    let third = claim_worker_slot(&LIVE, 2).expect("freed slot is reusable");
    drop((second, third));
    assert_eq!(LIVE.load(Ordering::Acquire), 0);
}

#[test]
fn shutdown_returns_while_a_connect_is_stuck() {
    let (entered_tx, entered_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let ended = Arc::new(AtomicBool::new(false));
    let connector = blocked_connector(entered_tx, release_rx, ended.clone(), Mutex::new(None));
    let link = V4Link::spawn(connector, 2_000_000, 6_000_000).expect("spawn link");
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("connector entered");

    let started = Instant::now();
    link.shutdown();
    let waited = started.elapsed();
    let ended_before_release = ended.load(Ordering::Acquire);
    // Let the abandoned worker's connect fail now, so the test ends cleanly.
    release_tx.send(()).unwrap_or_default();
    assert!(
        !ended_before_release,
        "shutdown must return before the blocked connector finishes"
    );
    assert!(
        // Allow scheduling slack around the 400 ms shutdown wait while
        // still rejecting the old join's two-second connector wait.
        waited < Duration::from_millis(1200),
        "shutdown waited {waited:?} for a stuck connect"
    );
    assert!(wait_for_flag(&ended), "abandoned worker never ended");
}
