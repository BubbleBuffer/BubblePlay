//! Local capture for the live session, with a Work/Game mode that can change.
//!
//! The shell owns one [`InputCapture`]. [`crate::input::SessionInput`] has no
//! way to change mode, so [`LiveInput`] keeps one of them and replaces it when
//! the mode changes. The replacement is staged in three steps:
//!
//! 1. A request drops the installed capture at once: its keyboard hook,
//!    ClipCursor and held input go before the network releases input.
//! 2. The network's `media-control` `mode` command is written, which releases
//!    input again on the net side. The write bumps `mode_revision`. A new
//!    capture queues its cursor sync at once, so building it earlier would let
//!    that release clear the sync.
//! 3. Only then is the new capture built.
//!
//! A `Stored` mode (no live socket) and a socket that drops while the write is
//! waited for need no write, so the new capture is built at once in those cases.
//! A manually released capture keeps its existing recapture hotkey; replacement
//! waits for the user to recapture, preserving their release intent.
//!
//! The UI thread asks through [`LiveInputControl::set_mode`] from any thread.
//! Steps run on the window thread in [`InputCapture::on_frame`], never inside a
//! message handler.

use std::sync::{atomic::AtomicBool, Arc, Mutex, MutexGuard};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};

use crate::{
    input::{paste::Paste, prefs::InputPrefs, Mode, SessionInput},
    model::StreamMode,
    net::{InputLink, LiveControls, ModeOutcome, SessionControls},
    surface::{InputCapture, Rect},
};

use crate::input::CaptureStatus;

/// Builds the capture for a mode, with its status handle when it has one.
/// The live client passes [`crate::input::SessionInput`]; tests pass a fake.
pub type CaptureFactory = Box<dyn FnMut(Mode) -> (Box<dyn InputCapture>, Option<CaptureStatus>)>;

/// The window-thread half of the adapter, as the shell sees it.
pub struct LiveInput {
    make: CaptureFactory,
    controls: SessionControls,
    /// None while the capture is dropped and waiting for the mode write.
    current: Option<Box<dyn InputCapture>>,
    /// The request whose drop has already been applied.
    seen_seq: u64,
    control: LiveInputControl,
    /// Read the installed capture's manual release intent without owning its policy.
    released: Box<dyn Fn() -> bool>,
    /// Where the app's chrome sits over the video; every new capture gets it.
    chrome: Vec<Rect>,
    /// Mode-chord presses of the installed capture already answered.
    toggles_seen: u32,
}

/// The latest mode request. Each accepted request gets a new `seq`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    mode: Mode,
    seq: u64,
    /// The net's number for this request. The new capture waits until the net
    /// has acknowledged it: written, or covered by the start mode of a new
    /// socket. `None` when no write is coming (stored or unchanged).
    ack: Option<u64>,
}

/// The cloneable handle the UI thread and the final report keep. Cheap to clone.
#[derive(Clone)]
pub struct LiveInputControl {
    controls: SessionControls,
    target: Arc<Mutex<Target>>,
    status: Arc<Mutex<Option<CaptureStatus>>>,
}

impl LiveInputControl {
    /// Asks for a pointer mode and sends the matching network mode. The
    /// installed capture changes on a later shell frame, once the write is done.
    pub fn set_mode(&self, mode: Mode) {
        let (outcome, request) = self.controls.request_mode(stream_mode(mode));
        // Already the network's mode, so nothing is sent. A write queued earlier
        // may still be pending, and the current target stays as it is.
        if outcome == ModeOutcome::Unchanged {
            return;
        }
        let mut target = lock(&self.target);
        *target = Target {
            mode,
            seq: target.seq + 1,
            // Queued on a live socket: its own write must be acknowledged.
            // Stored: nothing is written, so the capture may build at once.
            ack: (outcome == ModeOutcome::Queued).then_some(request),
        };
    }

    /// The mode most recently asked for. It is the installed mode once the
    /// next frame has run after the write.
    pub fn desired_mode(&self) -> Mode {
        lock(&self.target).mode
    }

    /// Status of the capture installed now. It changes with each mode switch,
    /// so read it when needed rather than keeping it.
    pub fn status(&self) -> Option<CaptureStatus> {
        lock(&self.status).clone()
    }
}

impl LiveInput {
    /// Where the app's chrome sits over the video (client pixels).
    pub(super) fn chrome(&self) -> &[Rect] {
        &self.chrome
    }

    /// Installs the capture for `mode` straight away, as the first shell
    /// input capture. `controls` must be the handle `NetConfig.controls` uses.
    pub fn new(
        mode: Mode,
        controls: SessionControls,
        mut make: CaptureFactory,
    ) -> (Self, LiveInputControl) {
        let (capture, status) = make(mode);
        let control = LiveInputControl {
            controls: controls.clone(),
            target: Arc::new(Mutex::new(Target {
                mode,
                seq: 0,
                ack: None,
            })),
            status: Arc::new(Mutex::new(status)),
        };
        let input = Self {
            make,
            controls,
            current: Some(capture),
            seen_seq: 0,
            chrome: Vec::new(),
            toggles_seen: 0,
            control: control.clone(),
            released: Box::new({
                let control = control.clone();
                move || {
                    control
                        .status()
                        .is_some_and(|status| status.snapshot().released)
                }
            }),
        };
        (input, control)
    }

    /// Moves the adapter toward the latest request. Does nothing when the
    /// installed capture is still right and no new request came in.
    fn advance(&mut self) {
        let target = *lock(&self.control.target);
        if target.seq != self.seen_seq {
            // Keep a manually released instance and its existing recapture
            // hotkey. Replacing it would reset SessionInput.requested to true
            // and take input again without a user recapture. Once recaptured,
            // the next frame installs the latest requested mode below.
            if self.current.is_some() && (self.released)() {
                return;
            }
            self.seen_seq = target.seq;
            // A new request: the installed capture goes now, before the write.
            self.current = None;
        }
        if self.current.is_some() {
            return;
        }
        if let Some(request) = target.ack {
            // Still waiting for this request's own write, which is where the net
            // releases input for it. A dropped socket sends no write, so it
            // builds at once.
            if self.controls.mode_acked() < request && self.controls.snapshot().connected {
                return;
            }
        }
        let (mut capture, status) = (self.make)(target.mode);
        capture.set_chrome(&self.chrome);
        self.current = Some(capture);
        self.toggles_seen = 0;
        *lock(&self.control.status) = status;
    }

    /// Ctrl+Alt+Shift+M on the installed capture asks for the other pointer mode, as in the
    /// browser.
    fn answer_mode_chord(&mut self) {
        let Some(status) = self.control.status() else {
            return;
        };
        let toggles = status.snapshot().mode_toggles;
        if toggles == self.toggles_seen {
            return;
        }
        self.toggles_seen = toggles;
        let other = match lock(&self.control.target).mode {
            Mode::Work => Mode::Game,
            Mode::Game => Mode::Work,
        };
        self.control.set_mode(other);
    }
}

impl InputCapture for LiveInput {
    fn on_message(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        self.current.as_mut()?.on_message(hwnd, msg, wparam, lparam)
    }

    fn captured(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|capture| capture.captured())
    }

    fn set_chrome(&mut self, chrome: &[Rect]) {
        self.chrome = chrome.to_vec();
        if let Some(capture) = self.current.as_mut() {
            capture.set_chrome(chrome);
        }
    }

    fn on_frame(&mut self, hwnd: HWND, video_px: Option<Rect>) {
        self.answer_mode_chord();
        self.advance();
        if let Some(capture) = self.current.as_mut() {
            capture.on_frame(hwnd, video_px);
        }
    }
}

/// The factory of a stream session: [`session_input_factory`] with Ctrl+V sending the local
/// clipboard's files or image to the PC.
pub fn live_session_input_factory(
    link: InputLink,
    stop: Arc<AtomicBool>,
    wake: Arc<dyn Fn() + Send + Sync>,
    live: &LiveControls,
) -> CaptureFactory {
    let paste =
        super::file_drop::paste_taker(link.clone(), live.files().clone(), live.clipboard().clone());
    with_paste(link, stop, wake, live.prefs(), Some(paste))
}

/// The live factory: a real [`SessionInput`] per mode, on the session's input
/// mailbox and stop flag, as the windowed session built it before.
pub fn session_input_factory(
    link: InputLink,
    stop: Arc<AtomicBool>,
    wake: Arc<dyn Fn() + Send + Sync>,
    prefs: InputPrefs,
) -> CaptureFactory {
    with_paste(link, stop, wake, prefs, None)
}

fn with_paste(
    link: InputLink,
    stop: Arc<AtomicBool>,
    wake: Arc<dyn Fn() + Send + Sync>,
    prefs: InputPrefs,
    paste: Option<Paste>,
) -> CaptureFactory {
    Box::new(move |mode: Mode| {
        // SessionInput's private allocator starts at zero. Release-all does
        // not reset the host watermark, so preserve the per-epoch wire space.
        link.restart_producer();
        let mut input = SessionInput::new(mode, link.capture_view(), stop.clone(), wake.clone())
            .with_prefs(prefs.clone());
        if let Some(paste) = &paste {
            input = input.with_paste(paste.clone());
        }
        let status = input.status();
        (Box::new(input) as Box<dyn InputCapture>, Some(status))
    })
}

/// The input mode a stream mode (the one the host and UI share) selects.
pub fn input_mode(mode: StreamMode) -> Mode {
    match mode {
        StreamMode::Work => Mode::Work,
        StreamMode::Game => Mode::Game,
    }
}

/// The stream mode an input mode corresponds to, for the network and the UI.
pub fn stream_mode(mode: Mode) -> StreamMode {
    match mode {
        Mode::Work => StreamMode::Work,
        Mode::Game => StreamMode::Game,
    }
}

/// Poisoned locks still hold a valid value here, so the adapter keeps working.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests;
