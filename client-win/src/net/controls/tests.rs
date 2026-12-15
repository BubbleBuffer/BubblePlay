use super::*;

const EPOCH: &str = "0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210";

fn monitor(selector: &str, selected: bool) -> MonitorEntry {
    MonitorEntry {
        selector: selector.into(),
        name: selector.into(),
        width: 1920,
        height: 1080,
        origin_x: 0,
        origin_y: 0,
        selected,
    }
}

/// Registered on EPOCH with DISPLAY1 selected and DISPLAY2 available.
fn connected() -> SessionControls {
    let controls = SessionControls::new();
    controls.epoch_registered(EPOCH);
    controls.apply_monitor_list(
        vec![monitor("DISPLAY1", true), monitor("DISPLAY2", false)],
        EPOCH,
    );
    controls
}

fn picked(controls: &SessionControls) -> Option<String> {
    controls.take_outbound(EPOCH).pick
}

#[test]
fn pick_before_registration_is_refused_and_stores_nothing() {
    let controls = SessionControls::new();
    controls.apply_monitor_list(vec![monitor("DISPLAY1", true)], EPOCH);
    assert_eq!(controls.pick_monitor("DISPLAY1"), PickOutcome::NotConnected);
    let snapshot = controls.snapshot();
    assert!(
        snapshot.monitors.is_empty(),
        "a list for an unregistered epoch is ignored"
    );
    assert_eq!(snapshot.pending, None);
    assert_eq!(snapshot.default_monitor, None);
}

#[test]
fn valid_pick_queues_one_command_and_becomes_the_default() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    let snapshot = controls.snapshot();
    assert_eq!(snapshot.pending.as_deref(), Some("DISPLAY2"));
    assert_eq!(snapshot.default_monitor.as_deref(), Some("DISPLAY2"));
    assert_eq!(picked(&controls).as_deref(), Some("DISPLAY2"));
    assert_eq!(picked(&controls), None, "a command is written once");
}

#[test]
fn second_pick_is_refused_until_a_list_or_error_clears_pending() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Pending);
    controls.apply_monitor_error(
        MonitorError {
            selector: Some("DISPLAY2".into()),
            reason: "busy".into(),
        },
        EPOCH,
    );
    assert_eq!(controls.snapshot().pending, None);
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
}

#[test]
fn a_valid_list_clears_pending_and_follows_the_new_selection() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    controls.apply_monitor_list(
        vec![monitor("DISPLAY1", false), monitor("DISPLAY2", true)],
        EPOCH,
    );
    let snapshot = controls.snapshot();
    assert_eq!(snapshot.pending, None);
    assert_eq!(snapshot.selected.as_deref(), Some("DISPLAY2"));
    assert_eq!(controls.pick_monitor("DISPLAY1"), PickOutcome::Queued);
}

#[test]
fn a_list_clears_a_pick_that_was_still_queued() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    controls.apply_monitor_list(
        vec![monitor("DISPLAY1", true), monitor("DISPLAY2", false)],
        EPOCH,
    );
    assert_eq!(controls.snapshot().pending, None);
    assert_eq!(
        picked(&controls),
        None,
        "the unwritten pick is dropped with the pending state"
    );
}

#[test]
fn an_error_clears_a_pick_that_was_still_queued() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    controls.apply_monitor_error(
        MonitorError {
            selector: Some("DISPLAY2".into()),
            reason: "busy".into(),
        },
        EPOCH,
    );
    assert_eq!(controls.snapshot().pending, None);
    assert_eq!(
        picked(&controls),
        None,
        "the unwritten pick is dropped with the pending state"
    );
}

#[test]
fn picking_the_selected_or_an_unknown_monitor_sends_nothing() {
    let controls = connected();
    assert_eq!(
        controls.pick_monitor("DISPLAY1"),
        PickOutcome::AlreadySelected
    );
    assert_eq!(
        controls.pick_monitor("DISPLAY9"),
        PickOutcome::UnknownMonitor
    );
    assert_eq!(controls.snapshot().pending, None);
    assert_eq!(picked(&controls), None);
}

#[test]
fn error_reason_stays_until_the_next_valid_list() {
    let controls = connected();
    controls.apply_monitor_error(
        MonitorError {
            selector: Some("DISPLAY2".into()),
            reason: "desktop unavailable".into(),
        },
        EPOCH,
    );
    let error = controls.snapshot().error.expect("error recorded");
    assert_eq!(error.selector.as_deref(), Some("DISPLAY2"));
    assert_eq!(error.reason, "desktop unavailable");
    controls.apply_monitor_list(vec![monitor("DISPLAY1", true)], EPOCH);
    assert_eq!(controls.snapshot().error, None);
}

#[test]
fn messages_and_commands_from_another_epoch_are_ignored() {
    let controls = connected();
    controls.apply_monitor_list(vec![monitor("DISPLAY2", true)], OTHER);
    controls.apply_monitor_error(
        MonitorError {
            selector: None,
            reason: "stale".into(),
        },
        OTHER,
    );
    let snapshot = controls.snapshot();
    assert_eq!(
        snapshot.selected.as_deref(),
        Some("DISPLAY1"),
        "stale list ignored"
    );
    assert_eq!(snapshot.error, None, "stale error ignored");

    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    assert_eq!(
        controls.take_outbound(OTHER).pick,
        None,
        "a command for EPOCH is not written on OTHER"
    );
    assert_eq!(
        controls.snapshot().pending,
        None,
        "the dropped pick is no longer pending"
    );
}

#[test]
fn epoch_restart_drops_pending_and_queued_commands_but_keeps_the_list() {
    let controls = connected();
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    controls.set_mode(StreamMode::Game);
    controls.epoch_restart();
    let snapshot = controls.snapshot();
    assert_eq!(snapshot.pending, None);
    assert!(!snapshot.connected);
    assert_eq!(snapshot.selected.as_deref(), Some("DISPLAY1"));
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::NotConnected);
    controls.epoch_registered(OTHER);
    let outbound = controls.take_outbound(OTHER);
    assert_eq!(outbound.pick, None);
    assert_eq!(outbound.mode, None);
}

#[test]
fn default_monitor_applies_once_on_the_first_list_of_the_run() {
    let controls = SessionControls::new();
    controls.set_default_monitor(Some("DISPLAY2".into()));
    controls.epoch_registered(EPOCH);
    controls.apply_monitor_list(
        vec![monitor("DISPLAY1", true), monitor("DISPLAY2", false)],
        EPOCH,
    );
    assert_eq!(picked(&controls).as_deref(), Some("DISPLAY2"));
    assert_eq!(controls.snapshot().pending.as_deref(), Some("DISPLAY2"));

    controls.epoch_restart();
    controls.epoch_registered(OTHER);
    controls.apply_monitor_list(
        vec![monitor("DISPLAY1", true), monitor("DISPLAY2", false)],
        OTHER,
    );
    assert_eq!(
        controls.take_outbound(OTHER).pick,
        None,
        "never retried after reconnect"
    );
}

#[test]
fn default_is_not_retried_after_an_error_on_the_first_list() {
    let controls = SessionControls::new();
    controls.set_default_monitor(Some("DISPLAY2".into()));
    controls.epoch_registered(EPOCH);
    controls.apply_monitor_list(
        vec![monitor("DISPLAY1", true), monitor("DISPLAY2", false)],
        EPOCH,
    );
    controls.apply_monitor_error(
        MonitorError {
            selector: Some("DISPLAY2".into()),
            reason: "busy".into(),
        },
        EPOCH,
    );
    controls.apply_monitor_list(
        vec![monitor("DISPLAY1", true), monitor("DISPLAY2", false)],
        EPOCH,
    );
    assert_eq!(picked(&controls), None);
}

#[test]
fn default_missing_from_the_first_list_is_not_applied_later() {
    let controls = SessionControls::new();
    controls.set_default_monitor(Some("DISPLAY9".into()));
    controls.epoch_registered(EPOCH);
    controls.apply_monitor_list(vec![monitor("DISPLAY1", true)], EPOCH);
    controls.set_default_monitor(Some("DISPLAY1".into()));
    controls.epoch_restart();
    controls.epoch_registered(OTHER);
    controls.apply_monitor_list(
        vec![monitor("DISPLAY1", false), monitor("DISPLAY2", true)],
        OTHER,
    );
    assert_eq!(controls.take_outbound(OTHER).pick, None);
}

#[test]
fn live_mode_change_queues_one_target_and_counts_when_written() {
    let controls = connected();
    assert_eq!(controls.set_mode(StreamMode::Game), ModeOutcome::Queued);
    assert_eq!(controls.set_mode(StreamMode::Work), ModeOutcome::Queued);
    assert_eq!(controls.set_mode(StreamMode::Game), ModeOutcome::Queued);
    assert_eq!(controls.snapshot().mode_revision, 0);
    let outbound = controls.take_outbound(EPOCH);
    assert_eq!(outbound.mode, Some(StreamMode::Game));
    controls.mark_mode_written(outbound.mode_request);
    assert_eq!(controls.snapshot().mode_revision, 1);
    assert_eq!(controls.snapshot().mode, StreamMode::Game);
}

#[test]
fn an_older_write_acknowledges_only_its_own_request() {
    let controls = connected();
    assert_eq!(controls.set_mode(StreamMode::Game), ModeOutcome::Queued);
    let older = controls.take_outbound(EPOCH);
    // A newer request is queued while the older write is still in flight.
    assert_eq!(controls.set_mode(StreamMode::Work), ModeOutcome::Queued);
    controls.mark_mode_written(older.mode_request);
    assert_eq!(controls.snapshot().mode_revision, 1);
    assert_eq!(
        controls.mode_acked(),
        older.mode_request,
        "the newer request is not on the wire"
    );

    let newer = controls.take_outbound(EPOCH);
    assert_eq!(newer.mode, Some(StreamMode::Work));
    assert!(newer.mode_request > older.mode_request);
    controls.mark_mode_written(newer.mode_request);
    assert_eq!(controls.mode_acked(), newer.mode_request);
}

#[test]
fn a_socket_that_registers_again_covers_the_requests_made_before_it() {
    let controls = connected();
    let (outcome, requested) = controls.request_mode(StreamMode::Game);
    assert_eq!(outcome, ModeOutcome::Queued);
    controls.epoch_restart();
    assert!(
        controls.mode_acked() < requested,
        "a dropped write is not acknowledged"
    );
    controls.epoch_registered(EPOCH);
    assert_eq!(
        controls.mode_acked(),
        requested,
        "signaling-start sends the configured mode"
    );
    assert_eq!(
        controls.snapshot().mode_revision,
        0,
        "a start mode is not a live write"
    );
}

#[test]
fn same_mode_is_unchanged_and_sends_nothing() {
    let controls = connected();
    assert_eq!(controls.set_mode(StreamMode::Work), ModeOutcome::Unchanged);
    assert_eq!(controls.take_outbound(EPOCH).mode, None);
}

#[test]
fn mode_before_connect_is_stored_for_signaling_start() {
    let controls = SessionControls::new();
    assert_eq!(controls.set_mode(StreamMode::Game), ModeOutcome::Stored);
    let snapshot = controls.snapshot();
    assert_eq!(snapshot.mode, StreamMode::Game);
    assert!(!snapshot.connected);
    assert_eq!(controls.configured_mode(), Some(StreamMode::Game));
}

#[test]
fn mode_target_is_dropped_on_epoch_restart() {
    let controls = connected();
    assert_eq!(controls.set_mode(StreamMode::Game), ModeOutcome::Queued);
    controls.epoch_restart();
    controls.epoch_registered(OTHER);
    assert_eq!(controls.take_outbound(OTHER).mode, None);
}

#[test]
fn seeded_mode_never_overrides_an_explicit_one() {
    let seeded = SessionControls::new();
    seeded.seed_mode(Some("game"));
    assert_eq!(seeded.configured_mode(), Some(StreamMode::Game));

    let explicit = SessionControls::new();
    explicit.initialize_mode(StreamMode::Game);
    explicit.seed_mode(Some("work"));
    assert_eq!(explicit.snapshot().mode, StreamMode::Game);

    let unset = SessionControls::new();
    unset.seed_mode(None);
    assert_eq!(
        unset.configured_mode(),
        None,
        "no mode leaves NetConfig.stream_mode alone"
    );
}

#[test]
fn notifier_runs_without_a_lock_and_reads_the_snapshot_it_was_told_about() {
    let controls = SessionControls::new();
    let seen: Arc<Mutex<Vec<ControlSnapshot>>> = Arc::default();
    let reader = controls.clone();
    let sink = Arc::clone(&seen);
    controls.set_notifier(Arc::new(move || {
        // Re-enters the controls. This deadlocks if the notifier runs under the state lock.
        sink.lock().unwrap().push(reader.snapshot());
    }));

    controls.epoch_registered(EPOCH);
    controls.apply_monitor_list(
        vec![monitor("DISPLAY1", true), monitor("DISPLAY2", false)],
        EPOCH,
    );
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Queued);
    assert_eq!(controls.set_mode(StreamMode::Game), ModeOutcome::Queued);
    // Unchanged calls and refused picks change nothing, so they must not wake the shell.
    assert_eq!(controls.set_mode(StreamMode::Game), ModeOutcome::Unchanged);
    assert_eq!(controls.pick_monitor("DISPLAY2"), PickOutcome::Pending);
    let outbound = controls.take_outbound(EPOCH);
    controls.mark_mode_written(outbound.mode_request);
    controls.epoch_restart();

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 6, "one wake per change, none for the no-ops");
    assert!(seen[0].connected);
    assert_eq!(seen[1].monitors.len(), 2);
    assert_eq!(seen[2].pending.as_deref(), Some("DISPLAY2"));
    assert_eq!(seen[3].mode, StreamMode::Game);
    // Writing the queued commands changes nothing visible; the pick stays pending until a host answer.
    assert_eq!(seen[4].mode_revision, 1);
    assert_eq!(seen[4].pending.as_deref(), Some("DISPLAY2"));
    assert!(!seen[5].connected && seen[5].pending.is_none());
}

#[test]
fn utf16_limits_match_the_browser_string_length() {
    // Two UTF-16 units per character, so 64 characters are 128 units.
    let astral = "\u{1F600}".repeat(64);
    assert!(within_utf16(&astral, MAX_SELECTOR_CHARS));
    assert!(!within_utf16(&format!("{astral}x"), MAX_SELECTOR_CHARS));
    // A surrogate pair is never split by the reason cap.
    let reason = format!("{}\u{1F600}", "a".repeat(MAX_ERROR_CHARS - 1));
    assert_eq!(
        utf16_prefix(&reason, MAX_ERROR_CHARS),
        "a".repeat(MAX_ERROR_CHARS - 1)
    );
}
