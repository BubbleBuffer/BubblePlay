//! Minimized: picture and sound stop, the connection stays, and restoring brings them back.

use std::sync::atomic::AtomicU8;

use bp_device_key::phase2::{E2eKeys, MediaKind, MediaSealer, CAP_MEDIA};

use super::*;
use crate::net::TransportChoice;

/// A run and its minimized flag.
fn start_pausable(
    scenarios: Vec<Scenario>,
    timing: Timing,
    adjust: impl FnOnce(&mut NetConfig),
) -> (Harness, Arc<AtomicBool>) {
    let paused = Arc::new(AtomicBool::new(false));
    let flag = paused.clone();
    let h = start_config(scenarios, timing, 8, move |config: &mut NetConfig| {
        config.paused = flag;
        adjust(config);
    });
    (h, paused)
}

/// Heartbeats and a dead time short enough to run out inside a test.
fn quick() -> Timing {
    Timing {
        heartbeat: Duration::from_millis(50),
        dead: Duration::from_secs(1),
        ..timing()
    }
}

fn closed(item: &Logged, on: &str) -> bool {
    matches!(item, Logged::Closed { path } if path == on)
}

fn sent(item: &Logged, on: &str, kind: &str) -> bool {
    matches!(item, Logged::Text { path, text }
        if path == on && text.contains(&format!("\"type\":\"{kind}\"")))
}

/// The media is sealed here because every new media socket starts with its own open record.
#[test]
fn minimized_closes_only_media_and_restoring_reopens_it_in_the_same_epoch() {
    let sockets = AtomicU8::new(0);
    let media = Step::Sealed(Arc::new(move |keys: &E2eKeys| {
        // A new salt for each media socket, as the PC does.
        let salt = [sockets.fetch_add(1, Relaxed) + 1; 32];
        let (mut sealer, open) = MediaSealer::new(keys, salt).expect("sealer");
        let picture = frame(true, 7, 1, b"payload-1");
        vec![
            open.to_vec(),
            sealer.seal(MediaKind::Video, &picture).expect("seal"),
        ]
    }));
    let host = Scenario {
        pc_caps: Some(vec![
            "control-aead-v1".into(),
            "dtls-bind-v1".into(),
            CAP_MEDIA.into(),
        ]),
        ..scenario(EPOCH_A, vec![media])
    };
    let (h, paused) = start_pausable(vec![host], quick(), |config| config.media_aead = true);
    let _ = until_frame(&h.events);
    let _ = drain_log(&h.relay.log, QUIET);

    paused.store(true, Relaxed);
    let _ = collect_until(&h.relay.log, |item| closed(item, "/media-ws"));
    // Longer than the dead time: signaling keeps its heartbeat and nothing counts as lost.
    thread::sleep(Duration::from_millis(1200));
    let seen = drain_log(&h.relay.log, QUIET);
    assert!(seen.iter().any(|item| sent(item, "/ws", "ping")), "{seen:?}");
    assert!(!seen.iter().any(|item| closed(item, "/ws")), "{seen:?}");
    assert_eq!(connect_count(&seen, "/ws") + connect_count(&seen, "/media-ws"), 0);

    paused.store(false, Relaxed);
    let (events, picture) = until_frame(&h.events);
    assert_eq!(events, vec![reset(1, "paused")]);
    assert_eq!((picture.local_epoch, picture.seq), (1, 1));
    let seen = collect_until(&h.relay.log, |item| sent(item, "/ws", "first-frame"));
    assert_eq!(connect_count(&seen, "/ws"), 0);
    assert_eq!(
        first_connect(&seen, "/media-ws").0,
        format!("pc={PC}&epoch={EPOCH_A}")
    );
    assert_eq!(h.stats.snapshot().attempts, 1);
    h.finish().expect("clean stop");
}

#[test]
fn a_disconnect_while_minimized_closes_signaling_and_ends_cleanly() {
    let (mut h, paused) =
        start_pausable(vec![scenario(EPOCH_A, vec![key(1)])], timing(), |_| {});
    let _ = until_frame(&h.events);
    paused.store(true, Relaxed);
    let _ = collect_until(&h.relay.log, |item| closed(item, "/media-ws"));
    h.stop.store(true, Relaxed);
    h.join().expect("clean stop");
    let _ = collect_until(&h.relay.log, |item| closed(item, "/ws"));
}

/// The run starts minimized and its first connection goes silent, so it reconnects meanwhile.
#[test]
fn signaling_lost_while_minimized_reconnects_without_media_until_restored() {
    let lost = Scenario {
        signal_silent: true,
        ..Scenario::new(EPOCH_A)
    };
    let (h, paused) = start_pausable(
        vec![lost, scenario(EPOCH_B, vec![key(1)])],
        quick(),
        |config| config.paused.store(true, Relaxed),
    );
    let connect = |item: &Logged| matches!(item, Logged::Connect { .. });
    let mut seen = collect_until(&h.relay.log, connect);
    seen.extend(collect_until(&h.relay.log, connect));
    seen.extend(drain_log(&h.relay.log, QUIET));
    assert_eq!(connect_count(&seen, "/ws"), 2, "{seen:?}");
    assert_eq!(connect_count(&seen, "/media-ws"), 0, "{seen:?}");

    paused.store(false, Relaxed);
    let (_, picture) = until_frame(&h.events);
    assert_eq!(picture.local_epoch, 2);
    h.finish().expect("clean stop");
}

/// The host takes one offer per epoch, so on the WebRTC route restoring takes a new one.
#[test]
fn restoring_on_webrtc_offers_again_in_a_new_epoch_without_counting_a_failure() {
    let (h, paused) = start_pausable(
        vec![Scenario::new(EPOCH_A), Scenario::new(EPOCH_B)],
        timing(),
        |config| config.transport = TransportChoice::WebRtc,
    );
    let _ = collect_until(&h.relay.log, |item| sent(item, "/ws", "offer"));
    paused.store(true, Relaxed);
    wait_for(|| {
        let lines = h.stats.log_lines();
        lines.iter().any(|line| line.starts_with("media paused"))
    });
    let _ = drain_log(&h.relay.log, QUIET);

    paused.store(false, Relaxed);
    let seen = collect_until(&h.relay.log, |item| sent(item, "/ws", "offer"));
    assert_eq!(connect_count(&seen, "/ws"), 1);
    assert_eq!(connect_count(&seen, "/media-ws"), 0);
    assert_eq!(h.stats.snapshot().local_epoch, 2);
    assert_eq!(h.stats.last_error(), None);
    h.finish().expect("clean stop");
}
