use super::*;
use serde_json::json;

const DESKTOP: (f64, f64) = (1920.0, 1080.0);

fn at(ms: u64, base: Instant) -> Instant {
    base + Duration::from_millis(ms)
}

fn view(zoom: f64, x: f64, y: f64) -> ZoomView {
    let side = 1.0 / zoom;
    ZoomView { zoom, visible: Area { x, y, w: side, h: side } }
}

fn state_with(view: ZoomView) -> SharpState {
    SharpState { view: Some(view), dirty: true, work: true, ..SharpState::default() }
}

fn media_view(revision: u32, state: &str, generation: u32) -> Value {
    json!({"type": "media-view", "state": state, "revision": revision, "generation": generation,
        "desktopWidth": 1920, "desktopHeight": 1080,
        "sourceX": 384, "sourceY": 208, "sourceWidth": 1152, "sourceHeight": 656})
}

#[test]
fn a_crop_starts_above_the_enter_zoom_and_ends_below_the_exit_zoom() {
    let visible = Area { x: 480.0, y: 270.0, w: 960.0, h: 540.0 };
    let crop = desired(2.0, visible, DESKTOP, false);
    // The view plus a tenth around it (at least 48 px), rounded out to 16 px.
    assert!(crop.enabled);
    assert_eq!(crop.area, Area { x: 384.0, y: 208.0, w: 1152.0, h: 656.0 });
    // 1.05 is below the way in and above the way out.
    assert!(!desired(1.05, visible, DESKTOP, false).enabled);
    assert!(desired(1.05, visible, DESKTOP, true).enabled);
    assert!(!desired(1.02, visible, DESKTOP, true).enabled);
    // A crop that saves almost nothing is not worth asking for.
    let nearly_all = Area { x: 0.0, y: 0.0, w: 1900.0, h: 1070.0 };
    assert!(!desired(1.2, nearly_all, DESKTOP, false).enabled);
}

#[test]
fn a_view_inside_the_running_crop_asks_for_nothing_and_one_outside_asks_again() {
    let base = Instant::now();
    let mut state = state_with(view(2.0, 0.25, 0.25));
    let request = state.step_with(true, at(0, base), true, true, Some(DESKTOP)).request.expect("a crop is asked for");
    assert!(request.enabled);
    state.media_view(&media_view(request.revision, "active", 2), Some(DESKTOP));
    state.view = Some(view(2.0, 0.26, 0.26));
    state.dirty = true;
    assert_eq!(state.step_with(true, at(200, base), true, true, Some(DESKTOP)), SharpStep::default());
    state.view = Some(view(2.0, 0.5, 0.5));
    state.dirty = true;
    assert!(state.step_with(true, at(400, base), true, true, Some(DESKTOP)).request.is_some());
}

#[test]
fn a_stalled_transition_asks_for_a_keyframe_then_the_full_desktop_and_gives_up_after_two() {
    let base = Instant::now();
    let mut state = state_with(view(2.0, 0.25, 0.25));
    assert!(state.step_with(true, at(0, base), true, true, Some(DESKTOP)).request.is_some());
    assert_eq!(state.step_with(true, at(1_000, base), true, true, Some(DESKTOP)), SharpStep::default());
    let stalled = state.step_with(true, at(1_500, base), true, true, Some(DESKTOP));
    assert!(stalled.keyframe && stalled.request.is_none());
    let full_request = state.step_with(true, at(3_000, base), true, true, Some(DESKTOP)).request;
    assert!(full_request.is_some_and(|r| !r.enabled && r.reason == FULL_REASON));
    assert!(state.step_with(true, at(4_500, base), true, true, Some(DESKTOP)).keyframe);
    assert!(state.step_with(true, at(6_000, base), true, true, Some(DESKTOP)).request.is_some());
    assert!(state.disabled);
}

#[test]
fn a_request_waits_for_the_socket_and_carries_the_wire_epoch() {
    let base = Instant::now();
    let mut state = state_with(view(2.0, 0.25, 0.25));
    assert_eq!(state.step_with(true, at(0, base), false, true, Some(DESKTOP)), SharpStep::default());
    let sent = state.step_with(true, at(10, base), true, true, Some(DESKTOP)).request.expect("sent");
    let message: Value = serde_json::from_str(&sent.message("epoch-1")).expect("json");
    assert_eq!(message["action"], "viewport");
    assert_eq!(message["epoch"], "epoch-1");
    assert_eq!(message["xQ16"], q16(384.0, 1920.0));
}

#[test]
fn a_frame_is_placed_by_its_generation_and_input_keeps_the_desktop_size() {
    let controls = SessionControls::new();
    let input = InputLink::default();
    controls.sharp_media_view(&media_view(1, "active", 7));
    // Frames of the crop's generation sit in the desktop at the crop; older ones are the whole
    // desktop. Input maps the pointer over the desktop either way.
    controls.sharp_frame(7);
    let crop = controls.sharp_view(None).expect("the crop is shown");
    let near = |a: f32, b: f64| (f64::from(a) - b).abs() < 1e-6;
    assert!(near(crop.x, 0.2) && near(crop.y, 208.0 / 1080.0) && near(crop.w, 0.6) && near(crop.h, 656.0 / 1080.0));
    assert_eq!((crop.desktop_w, crop.desktop_h), (1920, 1080));
    controls.dimensions(&input, 7, 1152, 656);
    assert_eq!((input.snapshot().width, input.snapshot().height), (1920, 1080));
    controls.sharp_frame(6);
    assert!(controls.sharp_view(None).is_none());
    controls.dimensions(&input, 6, 1920, 1080);
    assert_eq!((input.snapshot().width, input.snapshot().height), (1920, 1080));
}

#[test]
fn the_crop_laid_over_the_picture_is_the_one_of_the_frame_on_screen_not_the_last_one_received() {
    let controls = SessionControls::new();
    controls.sharp_media_view(&media_view(1, "active", 7));
    // Generation 7 is accepted, but the picture still shown is generation 6: no crop over it.
    controls.sharp_frame(7);
    assert!(controls.sharp_view(Some(6)).is_none());
    let crop = controls.sharp_view(Some(7)).expect("the crop of the frame on screen");
    assert!((crop.x - 0.2).abs() < 1e-6 && (crop.w - 0.6).abs() < 1e-6);
}

#[test]
fn a_view_at_the_desktop_edge_is_inside_a_crop_the_host_ended_two_pixels_short() {
    let base = Instant::now();
    let mut state = state_with(view(4.0, 0.75, 0.25));
    let request = state.step_with(true, at(0, base), true, true, Some(DESKTOP)).request.expect("a crop is asked for");
    let mut committed = media_view(request.revision, "active", 2);
    committed["sourceX"] = json!(1342);
    committed["sourceY"] = json!(220);
    committed["sourceWidth"] = json!(576);
    committed["sourceHeight"] = json!(368);
    state.media_view(&committed, Some(DESKTOP));
    state.dirty = true;
    assert_eq!(state.step_with(true, at(200, base), true, true, Some(DESKTOP)), SharpStep::default());
    // The same two pixels short in the middle of the desktop is a stale view and asks again.
    let mut state = state_with(view(4.0, 0.5, 0.25));
    let request = state.step_with(true, at(0, base), true, true, Some(DESKTOP)).request.expect("a crop is asked for");
    let mut short = media_view(request.revision, "active", 2);
    short["sourceX"] = json!(900);
    short["sourceY"] = json!(220);
    short["sourceWidth"] = json!(538);
    short["sourceHeight"] = json!(368);
    state.media_view(&short, Some(DESKTOP));
    state.dirty = true;
    assert!(state.step_with(true, at(200, base), true, true, Some(DESKTOP)).request.is_some());
}

#[test]
fn a_host_that_cannot_crop_is_not_asked_again_until_the_stream_restarts() {
    let base = Instant::now();
    let mut state = state_with(view(2.0, 0.25, 0.25));
    let asked = state.step_with(true, at(0, base), true, true, Some(DESKTOP)).request.unwrap();
    let answer = json!({"type": "media-view", "state": "full", "revision": asked.revision, "generation": 1,
        "reason": CROP_UNAVAILABLE, "desktopWidth": 1920, "desktopHeight": 1080,
        "sourceX": 0, "sourceY": 0, "sourceWidth": 1920, "sourceHeight": 1080});
    state.media_view(&answer, Some(DESKTOP));
    assert!(state.pending.is_none());
    assert_eq!(state.step_with(true, at(5_000, base), true, true, Some(DESKTOP)), SharpStep::default());
    // A new stream may start scaled again: one request per reset.
    state.reset();
    state.view = Some(view(2.0, 0.25, 0.25));
    assert!(state.step_with(true, at(10_000, base), true, true, Some(DESKTOP)).request.is_some());
}

#[test]
fn zooming_asks_the_host_for_a_crop() {
    let base = Instant::now();
    let mut state = state_with(view(4.0, 0.3, 0.3));
    assert!(state.step(at(0, base), true, true, Some(DESKTOP)).request.is_some());
}
