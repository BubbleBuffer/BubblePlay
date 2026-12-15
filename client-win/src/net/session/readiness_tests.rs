use super::*;
#[test]
fn rtc_first_frame_messages_match_browser_epoch_and_retry_reason() {
    let request: Value =
        serde_json::from_str(&rtc_first_frame_request("test-request")).unwrap();
    assert_eq!(request["transport"], "webrtc");
    assert!(request.get("epoch").is_none());
    let retry: Value = serde_json::from_str(&rtc_first_frame_keyframe(Codec::H264)).unwrap();
    assert!(retry["epoch"].is_null());
    assert_eq!(retry["reason"], "first-frame-timeout");
    assert_eq!(retry["protocol"], 4);
    assert_eq!(retry["codec"], "h264");
}
#[test]
fn desktop_state_reuses_inflight_but_never_completed_or_unavailable_presentation() {
    let mut epoch = Epoch {
        wire: "epoch".into(),
        ticket: "ticket".into(),
        request_id: "original".into(),
        codec: Codec::H264,
        host_present: true,
        presented: false,
        first_frame_deadline: Some(Instant::now() + Duration::from_secs(10)),
        first_frame_retried: false,
        first_frame_pending: false,
        input_generation: None,
        desktop_available: true,
        desktop_enabled: true,
        desktop_generation: Some(7),
        rtc_generation: 1,
        rtc_require_admission: false,
        rtc_admitted_timestamp: None,
    };
    assert!(!epoch.regate_desktop(Some(7), Duration::from_secs(10)));
    assert_eq!(epoch.request_id, "original");
    epoch.presented = true;
    epoch.input_generation = Some(7);
    epoch.first_frame_deadline = None;
    assert!(epoch.regate_desktop(Some(7), Duration::from_secs(10)));
    assert!(epoch.input_generation.is_none() && epoch.first_frame_pending && !epoch.presented);
    assert_ne!(epoch.request_id, "original");
    epoch.desktop_available = false;
    assert!(epoch.regate_desktop(Some(7), Duration::from_secs(10)));
    assert!(!epoch.first_frame_pending && epoch.first_frame_deadline.is_none());
    epoch.desktop_available = true;
    assert!(epoch.regate_desktop(Some(7), Duration::from_secs(10)));
    assert!(epoch.first_frame_pending && epoch.input_generation.is_none());
    assert!(epoch.regate_desktop(Some(8), Duration::from_secs(10)));
    assert_eq!(epoch.desktop_generation, Some(8));
}
