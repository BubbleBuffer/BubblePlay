//! What the network, the input adapter and the session view share, and how the network's
//! monitor and mode state is laid over the session state the UI shows. Used by the egui client
//! and by the Flutter app.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::{
    audio::AudioHandle,
    model::{Action, AppState, Monitor, PcKind, RemotePc, SessionNotice},
    net::{MonitorEntry, SessionControls},
};

use super::live_input::{input_mode, LiveInputControl};

/// What the session backend shares with the network and the input adapter.
/// `controls` is the same handle as `NetConfig.controls`; `input` is the
/// handle of the shell's live capture.
#[derive(Clone)]
pub struct SessionHandles {
    pub controls: SessionControls,
    pub input: LiveInputControl,
    /// The PC being viewed. Its last mode is shown on its entry in `pcs`.
    pub pc_id: String,
    pub pc_name: String,
    /// The sound player, when the session plays the stream's sound and the person can mute it
    /// (the Flutter app's session). The egui client has no sound control and passes None.
    pub audio: Option<AudioHandle>,
}

/// Puts the network's view over the session's state: the mode, the monitor
/// list with its selection, pending and error. Media numbers in `state` are
/// left alone.
///
/// The viewed PC is updated in place: only `last_mode` changes, and the other
/// PCs are kept. A PC missing from `state` is appended.
pub fn overlay_controls(state: &mut AppState, handles: &SessionHandles, presented: Option<u32>) {
    let controls = handles.controls.snapshot();
    match state.pcs.iter_mut().find(|pc| pc.id == handles.pc_id) {
        Some(pc) => {
            pc.last_mode = Some(controls.mode);
        }
        None => state.pcs.push(RemotePc {
            id: handles.pc_id.clone(),
            name: handles.pc_name.clone(),
            kind: PcKind::Desktop,
            online: true,
            last_mode: Some(controls.mode),
            ..Default::default()
        }),
    }
    if let Some(session) = state.session.as_mut() {
        session.mode = controls.mode;
        session.pc_id = handles.pc_id.clone();
        session.pc_name = handles.pc_name.clone();
        session.captured = handles
            .input
            .status()
            .is_some_and(|status| status.snapshot().captured);
        session.released = handles
            .input
            .status()
            .is_some_and(|status| status.snapshot().released);
        // The list is the network's, even when empty: an empty list is valid
        // and clears the monitors. Before the first list there are none.
        session.monitors = controls.monitors.iter().map(monitor_view).collect();
        session.monitor = controls
            .monitors
            .iter()
            .position(|m| m.selected)
            .unwrap_or(0);
        session.notice = controls.notice;
        session.secure = controls.secure;
        // The crop of the frame on screen when that is known, else of the last frame received.
        session.crop = handles.controls.sharp_view(presented);
        session.monitor_pending = controls.pending.is_some();
        session.monitor_error = controls.error.as_ref().map(|error| error.reason.clone());
        // Sound is the viewer's own mute, as in the browser.
        let live = handles.controls.live();
        session.quality = live.quality();
        session.quality_controls_available = controls.connected;
        session.follow_window_available = live.follow_available();
        session.follow_window = live.follow_shown();
        session.clipboard_pending = handles.controls.live().clipboard().pending();
        let secure = controls.notice == Some(SessionNotice::SecureDesktop);
        session.files = live.files().view(secure);
        session.audio_controls_available = handles.audio.is_some();
        if let Some(audio) = &handles.audio {
            session.audio = !audio.stats().muted;
        }
    }
}

/// Maps the host's monitor geometry to the picker. The wire has no refresh
/// rate; it is 0 here, which means unknown. Windows puts the primary monitor
/// at the desktop origin, so that is how `primary` is read.
fn monitor_view(entry: &MonitorEntry) -> Monitor {
    Monitor {
        selector: entry.selector.clone(),
        name: entry.name.clone(),
        width: entry.width,
        height: entry.height,
        refresh_hz: 0,
        x: entry.origin_x,
        y: entry.origin_y,
        primary: entry.origin_x == 0 && entry.origin_y == 0,
    }
}

/// Applies one session action: leave, mode, display, quality, follow and sound. Returns true when the caller should tell the UI something changed.
pub fn act(handles: &SessionHandles, stop: &AtomicBool, action: Action) -> bool {
    match action {
        Action::Disconnect => {
            stop.store(true, Ordering::Release);
            true
        }
        Action::SetMode(mode) => {
            // Same mode is a no-op, as in the browser's setPointerMode.
            if handles.controls.snapshot().mode == mode {
                return false;
            }
            // Queues the network's mode and moves the local capture once the mode write has
            // landed (see live_input).
            handles.input.set_mode(input_mode(mode));
            true
        }
        Action::SetMonitor(index) => {
            let snapshot = handles.controls.snapshot();
            // One pick at a time: the host has not answered the last one yet.
            if snapshot.pending.is_some() {
                return false;
            }
            let Some(entry) = snapshot.monitors.get(index) else {
                return false;
            };
            if entry.selector.is_empty() {
                return false;
            }
            handles.controls.pick_monitor(&entry.selector);
            true
        }
        Action::SetScrollSpeed(speed) => {
            handles.controls.live().prefs().set_scroll(speed.factor());
            true
        }
        Action::SetKeyboardLock(on) => {
            handles.controls.live().prefs().set_keyboard_lock(on);
            true
        }
        Action::SetAutoCopy(on) => {
            handles.controls.live().clipboard().set_auto_copy(on);
            true
        }
        Action::CopyRemoteClipboard => {
            handles.controls.live().clipboard().copy_now();
            true
        }
        Action::Files(action) => {
            handles.controls.live().files().act(action);
            true
        }
        Action::Retry => {
            handles.controls.live().request_retry();
            true
        }
        Action::DenySecurePrompt => handles.controls.deny_secure_prompt(),
        Action::SetZoomView { zoom, x, y, w, h } => {
            handles.controls.set_view(zoom, x, y, w, h);
            false
        }
        Action::SendShortcut(shortcut) => {
            handles.controls.live().send_shortcut(shortcut);
            true
        }
        Action::SetQuality(quality) => handles.controls.live().set_quality(quality),
        Action::SetFollowWindow(on) => {
            let live = handles.controls.live();
            live.follow_shown() != on && live.toggle_follow().is_some()
        }
        Action::SetAudio(on) => {
            let Some(audio) = &handles.audio else {
                return false;
            };
            // The stream keeps arriving; only what is played changes.
            audio.set_muted(!on);
            true
        }
        _ => false,
    }
}
