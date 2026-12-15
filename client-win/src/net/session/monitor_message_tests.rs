use super::*;
use crate::net::controls::{PickOutcome, SessionControls};

const EPOCH: &str = "0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210";

fn entry(selector: &str, selected: bool) -> Value {
    json!({ "selector": selector, "name": selector, "selected": selected })
}

/// Registered on EPOCH with DISPLAY1 selected and DISPLAY2 available.
fn connected() -> SessionControls {
    let controls = SessionControls::new();
    controls.epoch_registered(EPOCH);
    let list = json!({ "type": "monitor-list", "monitors": [entry("DISPLAY1", true), entry("DISPLAY2", false)] });
    assert!(monitor_message(&controls, EPOCH, &list));
    controls
}

#[test]
fn stale_epoch_error_does_not_clear_a_queued_pick() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    let stale = json!({ "type": "monitor-error", "epoch": OTHER, "selector": "DISPLAY2", "reason": "busy" });
    assert!(
        monitor_message(&controls, EPOCH, &stale),
        "a stale epoch counts as handled"
    );
    let snapshot = controls.snapshot();
    assert_eq!(snapshot.pending.as_deref(), Some("DISPLAY2"));
    assert_eq!(snapshot.error, None);
    assert_eq!(
        controls.take_outbound(EPOCH).pick.as_deref(),
        Some("DISPLAY2")
    );
}

#[test]
fn stale_epoch_error_does_not_clear_a_written_pick() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    assert_eq!(
        controls.take_outbound(EPOCH).pick.as_deref(),
        Some("DISPLAY2")
    );
    let stale = json!({ "type": "monitor-error", "epoch": OTHER, "reason": "busy" });
    assert!(monitor_message(&controls, EPOCH, &stale));
    assert_eq!(
        controls.snapshot().pending.as_deref(),
        Some("DISPLAY2"),
        "still waiting for the host"
    );
    let current = json!({ "type": "monitor-error", "epoch": EPOCH, "selector": "DISPLAY2", "reason": "busy" });
    assert!(monitor_message(&controls, EPOCH, &current));
    let snapshot = controls.snapshot();
    assert_eq!(
        snapshot.pending, None,
        "the matching error answers the pick"
    );
    assert_eq!(
        snapshot.error.map(|error| error.reason).as_deref(),
        Some("busy")
    );
}

#[test]
fn stale_epoch_list_is_not_applied_and_keeps_the_pending_pick() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    let stale = json!({ "type": "monitor-list", "epoch": OTHER, "monitors": [entry("DISPLAY1", false), entry("DISPLAY2", true)] });
    assert!(monitor_message(&controls, EPOCH, &stale));
    let snapshot = controls.snapshot();
    assert_eq!(
        snapshot.selected.as_deref(),
        Some("DISPLAY1"),
        "the stale selection is ignored"
    );
    assert_eq!(snapshot.pending.as_deref(), Some("DISPLAY2"));
}

#[test]
fn non_string_epoch_is_treated_as_stale() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    let odd = json!({ "type": "monitor-error", "epoch": 7, "reason": "busy" });
    assert!(monitor_message(&controls, EPOCH, &odd));
    assert_eq!(controls.snapshot().pending.as_deref(), Some("DISPLAY2"));
}

#[test]
fn matching_epoch_list_applies_and_clears_the_pending_pick() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    let current = json!({ "type": "monitor-list", "epoch": EPOCH, "monitors": [entry("DISPLAY1", false), entry("DISPLAY2", true)] });
    assert!(monitor_message(&controls, EPOCH, &current));
    let snapshot = controls.snapshot();
    assert_eq!(snapshot.selected.as_deref(), Some("DISPLAY2"));
    assert_eq!(snapshot.pending, None);
}

#[test]
fn messages_without_an_epoch_belong_to_the_current_socket() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    let error = json!({ "type": "monitor-error", "selector": "DISPLAY2", "reason": "busy" });
    assert!(monitor_message(&controls, EPOCH, &error));
    assert_eq!(controls.snapshot().pending, None);
    assert_eq!(
        controls
            .snapshot()
            .error
            .map(|error| error.reason)
            .as_deref(),
        Some("busy")
    );
}

#[test]
fn malformed_list_is_refused_and_changes_nothing() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    let malformed = json!({ "type": "monitor-list", "monitors": "DISPLAY2" });
    assert!(
        !monitor_message(&controls, EPOCH, &malformed),
        "the caller counts it as rejected"
    );
    let snapshot = controls.snapshot();
    assert_eq!(snapshot.pending.as_deref(), Some("DISPLAY2"));
    assert_eq!(snapshot.selected.as_deref(), Some("DISPLAY1"));
}

#[test]
fn only_monitor_switch_reasons_carry_held_input() {
    assert!(is_monitor_transition(
        &json!({ "reason": "monitor-switch" })
    ));
    assert!(is_monitor_transition(
        &json!({ "reason": "monitor-switched" })
    ));
    assert!(!is_monitor_transition(
        &json!({ "reason": "desktop-switched" })
    ));
    assert!(!is_monitor_transition(&json!({ "state": "unavailable" })));
}
