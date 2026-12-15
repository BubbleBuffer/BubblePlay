use super::*;

#[test]
fn a_mode_change_preserves_manual_release_until_the_user_recaptures() {
    use std::sync::atomic::Ordering;
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    take(&log);
    let released = Arc::new(AtomicBool::new(true));
    input.released = Box::new({
        let released = released.clone();
        move || released.load(Ordering::Relaxed)
    });

    control.set_mode(Mode::Game);
    input.on_frame(no_hwnd(), None);
    assert_eq!(
        take(&log),
        ["frame work"],
        "keep the released capture and its hotkey"
    );
    net_writes(&controls, &log);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["release", "write", "frame work"]);
    assert!(!input.captured());

    released.store(false, Ordering::Relaxed);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["drop work", "make game", "frame game"]);
    assert!(input.captured());
}

/// Shared, ordered record of what the adapter and the fake net did.
type Log = Arc<Mutex<Vec<String>>>;

const EPOCH: &str = "epoch-1";

/// Records what the adapter does to it, in order, into the log.
struct FakeCapture {
    id: &'static str,
    mode: Mode,
    log: Log,
}

impl InputCapture for FakeCapture {
    fn on_message(&mut self, _: HWND, _: u32, _: WPARAM, _: LPARAM) -> Option<LRESULT> {
        None
    }
    fn captured(&self) -> bool {
        self.mode == Mode::Game
    }
    fn on_frame(&mut self, _: HWND, _: Option<Rect>) {
        push(&self.log, format!("frame {}", self.id));
    }
}

impl Drop for FakeCapture {
    fn drop(&mut self) {
        push(&self.log, format!("drop {}", self.id));
    }
}

fn push(log: &Log, entry: String) {
    log.lock().unwrap().push(entry);
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.lock().unwrap())
}

fn fake(log: &Log) -> CaptureFactory {
    let log = log.clone();
    Box::new(move |mode: Mode| {
        let id = if mode == Mode::Game { "game" } else { "work" };
        push(&log, format!("make {id}"));
        let capture = FakeCapture {
            id,
            mode,
            log: log.clone(),
        };
        (Box::new(capture) as Box<dyn InputCapture>, None)
    })
}

/// A `/ws` socket on an epoch, as after `hello-ok`. Mode writes are queued.
fn connected() -> SessionControls {
    let controls = SessionControls::new();
    controls.epoch_registered(EPOCH);
    controls
}

/// What the net thread does with a queued mode: take it, release input
/// (clearing the queue), write it, then bump the revision.
fn net_writes(controls: &SessionControls, log: &Log) {
    let outbound = controls.take_outbound(EPOCH);
    if outbound.mode.is_some() {
        push(log, "release".into());
        push(log, "write".into());
        controls.mark_mode_written(outbound.mode_request);
    }
}

fn no_hwnd() -> HWND {
    HWND(std::ptr::null_mut())
}

#[test]
fn the_old_capture_drops_now_and_the_new_one_waits_for_the_write() {
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    assert_eq!(take(&log), ["make work"]);

    control.set_mode(Mode::Game);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["drop work"], "the old capture goes at once");

    input.on_frame(no_hwnd(), None);
    assert_eq!(
        take(&log),
        Vec::<String>::new(),
        "no build before the write"
    );

    net_writes(&controls, &log);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["release", "write", "make game", "frame game"]);
    assert_eq!(control.desired_mode(), Mode::Game);
}

#[test]
fn a_stored_mode_builds_at_once_because_nothing_is_written() {
    let log: Log = Arc::default();
    let controls = SessionControls::new();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    take(&log);

    control.set_mode(Mode::Game);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["drop work", "make game", "frame game"]);
}

#[test]
fn a_socket_that_drops_while_waiting_builds_without_a_write() {
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    take(&log);

    control.set_mode(Mode::Game);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["drop work"]);

    controls.epoch_restart();
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["make game", "frame game"]);
}

#[test]
fn an_older_write_that_lands_after_a_newer_request_does_not_build_early() {
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    take(&log);

    control.set_mode(Mode::Game);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["drop work"]);

    // The net has taken the Game write and is still writing it when the
    // user toggles back to Work.
    let older = controls.take_outbound(EPOCH);
    assert_eq!(older.mode, Some(StreamMode::Game));
    control.set_mode(Mode::Work);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), Vec::<String>::new());

    // The older write lands. The revision moves, but the Work request is not
    // on the wire, so no capture may be built yet.
    push(&log, "release".into());
    push(&log, "write".into());
    controls.mark_mode_written(older.mode_request);
    input.on_frame(no_hwnd(), None);
    assert_eq!(
        take(&log),
        ["release", "write"],
        "no capture before the newer write"
    );

    net_writes(&controls, &log);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["release", "write", "make work", "frame work"]);
}

#[test]
fn a_socket_that_reconnects_between_frames_builds_once_its_start_mode_is_sent() {
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    take(&log);

    control.set_mode(Mode::Game);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["drop work"]);

    // The socket drops and registers again before any frame sees it
    // disconnected. Its signaling-start carries the Game mode.
    controls.epoch_restart();
    controls.epoch_registered(EPOCH);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["make game", "frame game"]);
}

#[test]
fn a_write_that_lands_before_the_first_frame_still_drops_then_builds() {
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    take(&log);

    control.set_mode(Mode::Game);
    net_writes(&controls, &log);
    input.on_frame(no_hwnd(), None);
    assert_eq!(
        take(&log),
        ["release", "write", "drop work", "make game", "frame game"]
    );
}

#[test]
fn the_same_mode_asked_again_keeps_waiting_for_the_pending_write() {
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    take(&log);

    control.set_mode(Mode::Game);
    input.on_frame(no_hwnd(), None);
    control.set_mode(Mode::Game);
    input.on_frame(no_hwnd(), None);
    assert_eq!(
        take(&log),
        ["drop work"],
        "the pending write is still outstanding"
    );

    net_writes(&controls, &log);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["release", "write", "make game", "frame game"]);
}

#[test]
fn rapid_toggles_build_only_the_latest_written_mode() {
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    take(&log);

    control.set_mode(Mode::Game);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["drop work"]);

    // The outbox holds one mode, so the Game write is replaced by Work.
    control.set_mode(Mode::Work);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), Vec::<String>::new());

    net_writes(&controls, &log);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["release", "write", "make work", "frame work"]);
}

#[test]
fn toggling_back_to_the_installed_mode_still_rebuilds_after_the_write() {
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    take(&log);

    // Both requests land before any frame. The net still writes the Work
    // command and releases input for it, so the installed Work is rebuilt.
    control.set_mode(Mode::Game);
    control.set_mode(Mode::Work);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["drop work"]);

    net_writes(&controls, &log);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["release", "write", "make work", "frame work"]);
}

#[test]
fn a_request_for_the_installed_mode_with_no_write_keeps_the_capture() {
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    take(&log);

    control.set_mode(Mode::Work);
    input.on_frame(no_hwnd(), None);
    input.on_frame(no_hwnd(), None);
    assert_eq!(take(&log), ["frame work", "frame work"]);
}

#[test]
fn captured_and_messages_follow_the_installed_capture() {
    let log: Log = Arc::default();
    let controls = connected();
    let (mut input, control) = LiveInput::new(Mode::Work, controls.clone(), fake(&log));
    assert!(!input.captured());
    assert!(input
        .on_message(no_hwnd(), 0, WPARAM(0), LPARAM(0))
        .is_none());

    control.set_mode(Mode::Game);
    input.on_frame(no_hwnd(), None);
    assert!(
        !input.captured(),
        "nothing is installed while the write is awaited"
    );
    net_writes(&controls, &log);
    input.on_frame(no_hwnd(), None);
    assert!(
        input.captured(),
        "the Game capture is the installed one now"
    );
}

#[test]
fn stream_modes_map_to_input_policy() {
    assert_eq!(input_mode(StreamMode::Work), Mode::Work);
    assert_eq!(input_mode(StreamMode::Game), Mode::Game);
    assert_eq!(stream_mode(Mode::Work), StreamMode::Work);
    assert_eq!(stream_mode(Mode::Game), StreamMode::Game);
}
