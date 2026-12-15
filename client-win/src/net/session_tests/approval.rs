//! Ask-first access: a PC that offers `approval-v1` may keep the viewer waiting for its owner.

use super::*;
use crate::net::approval::{CAP_APPROVAL, DENIED, TIMED_OUT};
use crate::model::{Answerer, Outcome};
use crate::net::approval_outcome;

/// A PC that asks: its caps offer `approval-v1`, then it says `script` after them.
fn asking(epoch: &str, script: Vec<Step>) -> Scenario {
    Scenario {
        pc_caps: Some(vec![
            "control-aead-v1".into(),
            "dtls-bind-v1".into(),
            CAP_APPROVAL.into(),
        ]),
        pc_after_caps: script,
        host_present: true,
        ..Scenario::new(epoch)
    }
}

fn say(message: Value) -> Step {
    Step::Text(message.to_string())
}

fn waiting() -> Step {
    say(json!({"type": "approval", "state": "waiting", "seconds": 30}))
}

fn allowed(resume: Option<&str>) -> Step {
    say(json!({"type": "approval", "state": "allowed", "resume": resume}))
}

fn caps_messages(seen: &[Logged]) -> Vec<Value> {
    auth_messages(seen)
        .into_iter()
        .filter(|message| message["type"] == "caps")
        .collect()
}

fn started(item: &Logged) -> bool {
    matches!(item, Logged::Text { path, text } if path == "/ws" && text.contains("\"media-control\""))
}

/// The viewer lists `approval-v1` in its ctl caps (not in `auth-hello`), then holds everything
/// back while the PC waits for its owner, for longer than the handshake step may take, and goes
/// on only when the PC says `allowed`.
#[test]
fn nothing_but_caps_leaves_while_the_pc_asks_and_no_timer_ends_the_wait() {
    let script = vec![
        waiting(),
        Step::Pause(Duration::from_millis(2000)),
        allowed(Some("tok-1")),
    ];
    let short = Timing {
        handshake: Duration::from_millis(400),
        ..timing()
    };
    let h = start(vec![asking(EPOCH_A, script)], short, 8);
    wait_for(|| h.stats.approval_wait_secs().is_some());
    thread::sleep(Duration::from_millis(300));
    let held = drain_log(&h.relay.log, QUIET);
    let hello = &auth_messages(&held)[0];
    assert_eq!(hello["caps"], json!(["control-aead-v1", "dtls-bind-v1"]));
    let caps = caps_messages(&held);
    assert_eq!(caps.len(), 1, "{held:?}");
    assert!(caps[0]["caps"].as_array().unwrap().contains(&json!(CAP_APPROVAL)));
    assert!(caps[0].get("resume").is_none(), "a new connection holds no token");
    let signal = texts(&held, "/ws");
    assert!(
        !signal.iter().any(|m| m["type"] == "media-control" || m["type"] == "first-frame"),
        "media start went out before the PC allowed: {signal:?}"
    );
    collect_until(&h.relay.log, started);
    assert_eq!(h.stats.approval_wait_secs(), None);
    h.finish().expect("clean stop");
}

/// Denied and no answer end the session at once: no reconnect that would ask the owner again,
/// and the error is the one the app reads as that outcome.
#[test]
fn a_denied_or_unanswered_ask_ends_the_session_without_a_reconnect() {
    for (state, text, want) in [
        ("denied", DENIED, Outcome::Denied { by: Answerer::Pc }),
        ("timeout", TIMED_OUT, Outcome::TimedOut),
    ] {
        let end = say(json!({"type": "approval", "state": state, "retryInSecs": 15}));
        let mut h = start(vec![asking(EPOCH_A, vec![waiting(), end])], timing(), 8);
        let error = h.join().expect_err("the PC's answer ends the session");
        assert!(error.to_string().contains(text), "{error}");
        assert_eq!(approval_outcome(&error.to_string()), Some(want));
        let seen = drain_log(&h.relay.log, QUIET);
        let connects = seen
            .iter()
            .filter(|item| matches!(item, Logged::Connect { path, .. } if path == "/ws"))
            .count();
        assert_eq!(connects, 1, "no reconnect after {state}");
        assert!(!seen.iter().any(started), "{state}: media start went out");
    }
}

/// An automatic reconnect of the same session brings the token the PC gave; a user who stops
/// while the owner is being asked tells the PC with `bye`.
#[test]
fn a_reconnect_carries_the_resume_token_and_cancelling_says_bye() {
    let first = Scenario {
        close_in_session: Some(1001),
        ..asking(EPOCH_A, vec![allowed(Some("tok-9"))])
    };
    let h = start(vec![first, asking(EPOCH_B, vec![allowed(None)])], timing(), 8);
    let seen = collect_until(&h.relay.log, |item| {
        matches!(item, Logged::Auth { text, .. } if text.contains("tok-9"))
    });
    let caps = caps_messages(&seen);
    assert_eq!(caps.len(), 2, "{seen:?}");
    assert!(caps[0].get("resume").is_none());
    assert_eq!(caps[1]["resume"], "tok-9");
    h.finish().expect("clean stop");

    let h = start(vec![asking(EPOCH_A, vec![waiting(), Step::Pause(Duration::from_secs(3))])], timing(), 8);
    wait_for(|| h.stats.approval_wait_secs().is_some());
    h.stop.store(true, Relaxed);
    let seen = collect_until(&h.relay.log, |item| {
        matches!(item, Logged::Text { text, .. } if text.contains("\"bye\""))
    });
    assert!(!seen.iter().any(started));
    h.finish().expect("clean stop");
}

/// An older PC (no `approval-v1` in its caps) is joined exactly as before: no wait, nothing held
/// back, even with a handshake step far shorter than any ask-first wait.
#[test]
fn a_pc_without_approval_v1_is_never_waited_for() {
    let older = scenario(EPOCH_A, vec![key(1)]);
    let short = Timing {
        handshake: Duration::from_millis(400),
        ..timing()
    };
    let h = start(vec![older], short, 8);
    let _ = until_frame(&h.events);
    assert_eq!(h.stats.approval_wait_secs(), None);
    let seen = drain_log(&h.relay.log, QUIET);
    let signal = texts(&seen, "/ws");
    assert!(signal.iter().any(|m| m["type"] == "media-control"), "{signal:?}");
    assert!(!signal.iter().any(|m| m["type"] == "bye"));
    h.finish().expect("clean stop");
}
