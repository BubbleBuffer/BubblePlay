//! The running stream session of the app, and the C ABI the Windows runner uses to reach it.
//!
//! One session at a time lives in a process-wide slot. The backend starts and stops it on the
//! platform thread (the thread Dart's synchronous calls run on, which also runs the window
//! procedure), and the runner's stream plugin calls the `bp_stream_*` functions below from that
//! same thread: window messages for the input capture, the video rectangle from Dart, and the
//! shared texture handle for the Flutter texture. Video never passes through Dart or the
//! bridge: the session draws into shared D3D11 textures and the engine samples them.
//!
//! Without Windows there is no session: [`start`] fails and the runner functions do not exist.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use bubbleplay_client::model::{Session, StreamMode, ViewerSettings};
use bubbleplay_client::net::ViewerAuth;

/// What the backend hands over to start a session.
pub struct Start {
    pub viewer: ViewerAuth,
    pub relay: String,
    pub pc_id: String,
    pub pc_name: String,
    pub mode: StreamMode,
    pub settings: ViewerSettings,
    pub on_change: Arc<dyn Fn() + Send + Sync>,
}

/// The state of the running session for the snapshot.
pub struct Status {
    pub session: Session,
    /// The session ended by itself; `error` is the last worker error, if any.
    pub ended: bool,
    pub error: Option<String>,
    /// Seconds the PC has been asking its owner whether this session may start, if it does.
    pub approval_wait: Option<u32>,
}

static PREVIEWS: OnceLock<bubbleplay_client::net::MonitorPreviews> = OnceLock::new();

/// The process-wide store of the host's monitor snapshots (`monitor-previews-v1`). Every
/// session shares it and clears it when a connection opens or ends.
pub fn previews() -> &'static bubbleplay_client::net::MonitorPreviews {
    PREVIEWS.get_or_init(bubbleplay_client::net::MonitorPreviews::new)
}

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
pub fn start(_: Start) -> anyhow::Result<()> {
    anyhow::bail!("streaming is only available on Windows")
}
#[cfg(not(windows))]
pub fn status() -> Option<Status> {
    None
}
#[cfg(not(windows))]
pub fn act(_: bubbleplay_client::model::Action) -> bool {
    false
}
#[cfg(not(windows))]
pub fn stop() {}
#[cfg(not(windows))]
pub fn presented_generation() -> u32 {
    0
}

#[allow(dead_code)]
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::applog;
    use anyhow::Result;
    use bubbleplay_client::{
        input::forward::{self, Forwarder},
        model::Action,
        stream::{
            file_drop,
            player::{StreamParams, StreamSession},
        },
        surface::Rect,
    };
    use serde_json::json;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    };
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};

    /// The session is only touched on the platform thread, except `is_stopped`, `front`, `state`,
    /// `act` and `stop`, which are thread safe. The capture inside is not `Send`.
    struct Slot(StreamSession);
    unsafe impl Send for Slot {}

    static SESSION: Mutex<Option<Slot>> = Mutex::new(None);
    static FRAME: OnceLock<Mutex<Option<extern "C" fn()>>> = OnceLock::new();
    /// Told when the PC's cursor has a new position to read (any thread).
    static CURSOR: Mutex<Option<extern "C" fn()>> = Mutex::new(None);
    /// The shell wants cursor wakes (zoomed and following); a session that starts later gets it.
    static FOLLOW: AtomicBool = AtomicBool::new(false);
    /// The window is minimized. Every session reads this one flag, so one that starts meanwhile
    /// begins without picture and sound.
    static PAUSED: OnceLock<Arc<AtomicBool>> = OnceLock::new();

    /// The subclass on the Flutter view window. It belongs to the platform thread, like the
    /// session, and is only touched there.
    struct Attached(Forwarder);
    unsafe impl Send for Attached {}
    static FORWARDER: Mutex<Option<Attached>> = Mutex::new(None);
    /// The drop target on the same window, also only touched on the platform thread.
    struct Dropping(file_drop::FileDropTarget);
    unsafe impl Send for Dropping {}
    static DROP_TARGET: Mutex<Option<Dropping>> = Mutex::new(None);
    /// Where the session chrome sits over the video, the last the app reported (physical
    /// pixels); a session that starts later gets it too.
    static CHROME: Mutex<Vec<Rect>> = Mutex::new(Vec::new());
    /// The capture state last written to the log.
    static LOGGED: Mutex<Option<String>> = Mutex::new(None);

    fn paused_flag() -> &'static Arc<AtomicBool> {
        PAUSED.get_or_init(Arc::default)
    }

    fn frame_cb() -> &'static Mutex<Option<extern "C" fn()>> {
        FRAME.get_or_init(|| Mutex::new(None))
    }

    /// Starts a session; replaces and drops a running one first. Platform thread only.
    pub fn start(params: Start) -> Result<()> {
        stop();
        let session = StreamSession::start(StreamParams {
            viewer: params.viewer,
            relay: params.relay,
            pc_id: params.pc_id,
            pc_name: params.pc_name,
            mode: params.mode,
            settings: params.settings,
            on_frame: Arc::new(|| {
                let callback = *lock(frame_cb());
                if let Some(callback) = callback {
                    callback();
                }
            }),
            on_view: Some(params.on_change.clone()),
            on_change: throttled(params.on_change),
            log_hook: Some(crate::ctl_log::hook()),
            previews: Some(super::previews().clone()),
            paused: paused_flag().clone(),
        })?;
        let mut slot = Slot(session);
        slot.0.set_chrome(&lock(&CHROME));
        let feed = bubbleplay_client::stream::cursor_feed(&slot.0);
        feed.set_hook(Arc::new(|| {
            if let Some(callback) = *lock(&CURSOR) {
                callback();
            }
        }));
        feed.want(FOLLOW.load(Ordering::Acquire));
        *lock(&SESSION) = Some(slot);
        *lock(&LOGGED) = None;
        Ok(())
    }

    /// The state change callback fires on every network event; the UI needs about four a
    /// second, but a change must never be lost, so a call inside the window is delivered late.
    fn throttled(inner: Arc<dyn Fn() + Send + Sync>) -> Arc<dyn Fn() + Send + Sync> {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use std::time::{Duration, Instant};
        let epoch = Instant::now();
        let last = Arc::new(AtomicU64::new(0));
        let pending = Arc::new(AtomicBool::new(false));
        Arc::new(move || {
            let now = epoch.elapsed().as_millis() as u64 + 1;
            let before = last.load(Ordering::Acquire);
            if before == 0 || now.saturating_sub(before) >= 250 {
                last.store(now, Ordering::Release);
                inner();
            } else if !pending.swap(true, Ordering::AcqRel) {
                let inner = inner.clone();
                let pending = pending.clone();
                let last = last.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(250));
                    pending.store(false, Ordering::Release);
                    last.store(epoch.elapsed().as_millis() as u64 + 1, Ordering::Release);
                    inner();
                });
            }
        })
    }

    pub fn status() -> Option<Status> {
        let guard = lock(&SESSION);
        let slot = guard.as_ref()?;
        let session = &slot.0;
        Some(Status {
            session: session.state(),
            ended: session.is_stopped(),
            error: session.last_error(),
            approval_wait: bubbleplay_client::stream::approval_wait_secs(session),
        })
    }

    /// The media generation of the last frame shown; 0 before the first or without a session.
    pub fn presented_generation() -> u32 {
        lock(&SESSION)
            .as_ref()
            .map_or(0, |slot| slot.0.presented_generation())
    }

    pub fn act(action: Action) -> bool {
        let fields = serde_json::to_value(&action).unwrap_or_default();
        applog::info("stream::control", "Session action", json!({ "action": fields }));
        lock(&SESSION)
            .as_ref()
            .is_some_and(|slot| slot.0.act(action))
    }

    /// Ends the session and releases the capture. Platform thread only.
    pub fn stop() {
        let slot = lock(&SESSION).take();
        drop(slot);
    }

    fn hwnd_of(value: isize) -> HWND {
        HWND(value as *mut _)
    }

    /// Whether a session is running.
    #[no_mangle]
    pub extern "C" fn bp_stream_active() -> bool {
        lock(&SESSION).is_some()
    }

    /// Registers the function called whenever a new picture is ready. It may run on any thread.
    #[no_mangle]
    pub extern "C" fn bp_stream_set_frame_callback(callback: Option<extern "C" fn()>) {
        *lock(frame_cb()) = callback;
    }

    /// Registers the function called when the PC's cursor has a new position, once per burst
    /// and only while [`bp_stream_follow_cursor`] is on. It may run on any thread.
    #[no_mangle]
    pub extern "C" fn bp_stream_set_cursor_callback(callback: Option<extern "C" fn()>) {
        *lock(&CURSOR) = callback;
    }

    /// Whether the shell wants cursor wakes: the view is zoomed and follows the cursor.
    #[no_mangle]
    pub extern "C" fn bp_stream_follow_cursor(on: bool) {
        FOLLOW.store(on, Ordering::Release);
        if let Some(slot) = lock(&SESSION).as_ref() {
            bubbleplay_client::stream::cursor_feed(&slot.0).want(on);
        }
    }

    /// Whether the window is minimized. Called from the window procedure, so it takes no lock.
    #[no_mangle]
    pub extern "C" fn bp_stream_set_paused(paused: bool) {
        paused_flag().store(paused, Ordering::Release);
    }

    /// The newest cursor position as fractions of the desktop; false when the PC shows no
    /// cursor on the picture. Re-arms the wake.
    ///
    /// # Safety
    /// Both pointers must be valid for writes.
    #[no_mangle]
    pub unsafe extern "C" fn bp_stream_cursor(x: *mut f32, y: *mut f32) -> bool {
        let at = lock(&SESSION)
            .as_ref()
            .and_then(|slot| bubbleplay_client::stream::cursor_feed(&slot.0).take());
        let Some((cx, cy)) = at else {
            return false;
        };
        unsafe {
            *x = cx;
            *y = cy;
        }
        true
    }

    /// The picture to show: writes the shared handle, width, height and serial. Returns false
    /// before the first frame or without a session.
    ///
    /// # Safety
    /// All four pointers must be valid for writes.
    #[no_mangle]
    pub unsafe extern "C" fn bp_stream_front(
        handle: *mut isize,
        width: *mut u32,
        height: *mut u32,
        serial: *mut u64,
    ) -> bool {
        let Some(front) = lock(&SESSION).as_ref().and_then(|slot| slot.0.front()) else {
            return false;
        };
        unsafe {
            *handle = front.handle;
            *width = front.width;
            *height = front.height;
            *serial = front.serial;
        }
        true
    }

    /// Where the video sits in the window's client area, physical pixels; width or height 0
    /// clears it. Platform thread only.
    #[no_mangle]
    pub extern "C" fn bp_stream_set_rect(hwnd: isize, x: f32, y: f32, w: f32, h: f32) {
        if let Some(slot) = lock(&SESSION).as_mut() {
            let rect = (w > 0.0 && h > 0.0).then_some(Rect { x, y, w, h });
            slot.0.set_video_rect(hwnd_of(hwnd), rect);
        }
    }

    /// Window procedure hook: offers a message to the input capture. Returns true when it was
    /// handled; the result is then written to `result`. Platform thread only.
    ///
    /// # Safety
    /// `result` must be valid for writes.
    #[no_mangle]
    pub unsafe extern "C" fn bp_stream_message(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
        result: *mut isize,
    ) -> bool {
        // Never block the window procedure, and never re-enter from inside `start`.
        match dispatch(hwnd_of(hwnd), msg, WPARAM(wparam), LPARAM(lparam)) {
            Some(LRESULT(value)) => {
                unsafe { *result = value };
                true
            }
            None => false,
        }
    }

    /// Offers a message to the running session's capture; never blocks and never re-enters.
    fn dispatch(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let mut guard = SESSION.try_lock().ok()?;
        let session = &mut guard.as_mut()?.0;
        session.on_message(hwnd, msg, wparam, lparam)
    }

    /// Takes files dropped on the Flutter view window: the PC gets them where they were let go.
    fn register_drop(child: isize) {
        // The session is only tried for: a drag event during a session change is ignored.
        fn with<T>(f: impl FnOnce(&StreamSession) -> T) -> Option<T> {
            SESSION.try_lock().ok().and_then(|g| g.as_ref().map(|s| f(&s.0)))
        }
        let hooks = file_drop::DropHooks {
            over: Box::new(|drag, x, y| with(|s| s.drag_over(drag, x, y)).unwrap_or(false)),
            leave: Box::new(|end| {
                with(|s| s.drag_end(end));
            }),
            dropped: Box::new(|paths, x, y| {
                with(|s| {
                    applog::info("stream::files", "Drop point", s.drop_report(x, y));
                    s.drop_files(paths, x, y)
                })
                .unwrap_or(false)
            }),
        };
        match file_drop::FileDropTarget::register(hwnd_of(child), hooks) {
            Ok(target) => *lock(&DROP_TARGET) = Some(Dropping(target)),
            Err(error) => applog::error(None, "stream::files", "File drop is not available", &error),
        }
    }

    /// Forwards the mouse, keyboard and cursor messages of the Flutter view (a child of `top`)
    /// to the capture. Platform thread only. Returns false when the window cannot be hooked.
    #[no_mangle]
    pub extern "C" fn bp_stream_attach(top: isize, child: isize) -> bool {
        let handler = Box::new(dispatch);
        match forward::attach(hwnd_of(top), hwnd_of(child), handler) {
            Ok(forwarder) => {
                *lock(&FORWARDER) = Some(Attached(forwarder));
                register_drop(child);
                true
            }
            Err(error) => {
                applog::error(None, "stream::input", "Input forwarding failed", &error);
                false
            }
        }
    }

    /// Stops forwarding. Platform thread only.
    #[no_mangle]
    pub extern "C" fn bp_stream_detach() {
        let attached = lock(&FORWARDER).take();
        drop(attached);
        drop(lock(&DROP_TARGET).take());
    }

    /// The session chrome over the video: `count` rectangles of four floats (x, y, width,
    /// height), physical pixels of the client area. Pointer input there stays with the app.
    /// Platform thread only.
    ///
    /// # Safety
    /// `rects` must point to `count * 4` floats, or be null when `count` is 0.
    #[no_mangle]
    pub unsafe extern "C" fn bp_stream_set_chrome(rects: *const f32, count: usize) {
        let numbers: &[f32] = if rects.is_null() || count == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(rects, count * 4) }
        };
        let chrome: Vec<Rect> = numbers
            .chunks_exact(4)
            .map(|n| Rect {
                x: n[0],
                y: n[1],
                w: n[2],
                h: n[3],
            })
            .collect();
        if let Some(slot) = lock(&SESSION).as_mut() {
            slot.0.set_chrome(&chrome);
        }
        *lock(&CHROME) = chrome;
    }

    /// Writes the capture state to the log when it changed: what the capture does with the
    /// pointer and keyboard, and why it stopped.
    fn log_capture(slot: &Slot) {
        let Some(snapshot) = slot.0.capture_snapshot() else {
            return;
        };
        let line = format!(
            "{} {} {} {} {:?}",
            snapshot.captured, snapshot.video_focused, snapshot.input_ready, snapshot.reason,
            snapshot.error
        );
        let mut logged = lock(&LOGGED);
        if logged.as_deref() == Some(line.as_str()) {
            return;
        }
        applog::info(
            "stream::input",
            "Capture state",
            json!({
                "captured": snapshot.captured,
                "videoFocused": snapshot.video_focused,
                "inputReady": snapshot.input_ready,
                "focused": snapshot.focused,
                "released": snapshot.released,
                "mode": snapshot.mode,
                "reason": snapshot.reason,
                "error": snapshot.error,
            }),
        );
        *logged = Some(line);
    }

    /// Copies new net log lines (decoder errors among them) to the app's own log, so they
    /// survive even when the host never receives them.
    fn log_net(slot: &Slot) {
        static SEEN: Mutex<u64> = Mutex::new(0);
        let mut seen = lock(&SEEN);
        for line in slot.0.new_log_lines(&mut seen) {
            applog::info("stream::net", &line, json!({}));
        }
    }

    /// The capture's per-frame step; the runner calls it from a timer.
    #[no_mangle]
    pub extern "C" fn bp_stream_tick(hwnd: isize) {
        if let Ok(mut guard) = SESSION.try_lock() {
            if let Some(slot) = guard.as_mut() {
                slot.0.tick(hwnd_of(hwnd));
                log_capture(slot);
                log_net(slot);
            }
        }
    }
}
