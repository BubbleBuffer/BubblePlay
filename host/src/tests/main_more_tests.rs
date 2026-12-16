use super::*;

#[test]
fn device_replacement_below_active_rung_stages_exact_native_until_admitted() {
    let mut state = ProfileTransition::new(Profile::Full, Profile::Full);
    let native = VideoMode::native(1600, 900, 60);
    assert_eq!(encoder_mode_for_capture(&mut state, 1600, 900), native);
    assert_eq!(state.active(), Profile::Full);
    assert!(!state.is_pinned());
    assert_eq!(state.staged, Some((native, "native-size-fallback")));
    assert!(commit_matching_transition(
        &mut state,
        PendingSubmittedIdr {
            id: 11,
            mode: native,
            reason: "native-size-fallback"
        },
        11
    ));
    assert!(state.is_pinned());
    assert_eq!(state.active, native);
    assert_eq!(
        state.pending_announcement(),
        Some((native, "native-size-fallback"))
    );
}

#[test]
fn cached_native_startup_replay_preserves_fallback_reason_for_admission() {
    let mut state = ProfileTransition::new(Profile::Full, Profile::Full);
    let native = encoder_mode_for_capture(&mut state, 1600, 900);
    let pending = cached_replay_transition(&state, native, 12).unwrap();
    assert_eq!(pending.reason, "native-size-fallback");
    assert!(commit_matching_transition(&mut state, pending, 12));
    assert!(state.is_pinned());
    assert_eq!(state.active, native);
}

#[test]
fn failed_target_keeps_fallback_profile_for_cache_and_announcement() {
    let mut state = ProfileTransition::new(Profile::Balanced, Profile::Full);
    state.pin(Profile::Balanced, 30, "encoder-fallback");
    assert_eq!(state.active(), Profile::Balanced);
    assert_eq!(state.active_fps(), 30);
    assert_eq!(
        state.pending_announcement(),
        Some((VideoMode::rung(Profile::Balanced), "encoder-fallback"))
    );
}
