//! Adapts the existing UI and shell to a bounded development session.
//! All drawing remains in the UI track; this module only supplies state and
//! forwards the shell's existing close/capture requests.

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use crate::{
    model::{Action, AppState, Backend, Notifier, RemotePc},
    net::SessionControls,
    shell::{FrameRequests, ShellApp, WindowCommand, WindowInfo},
    ui,
};

use crate::stream::control::{overlay_controls, SessionHandles};
use crate::stream::live_input::LiveInputControl;

pub struct SessionBackend {
    /// Media and transport numbers for the session. The controls are overlaid on top.
    pub poll: Arc<dyn Fn() -> AppState + Send + Sync>,
    pub handles: SessionHandles,
    pub stop: Arc<AtomicBool>,
    pub notifier: Option<Notifier>,
}

impl SessionBackend {
    /// Builds the backend for the session of `pc`. The saved default monitor of
    /// `pc` is handed to `controls` here, in memory, so it must run before
    /// `net::run` starts: the network applies it on the first valid list.
    pub fn new(
        poll: Arc<dyn Fn() -> AppState + Send + Sync>,
        controls: SessionControls,
        input: LiveInputControl,
        pc: &RemotePc,
        stop: Arc<AtomicBool>,
    ) -> Self {
        controls.set_default_monitor(pc.default_monitor.clone());
        Self {
            poll,
            handles: SessionHandles {
                controls,
                input,
                pc_id: pc.id.clone(),
                pc_name: pc.name.clone(),
                audio: None,
            },
            stop,
            notifier: None,
        }
    }

    fn wake(&self) {
        if let Some(notify) = &self.notifier {
            notify();
        }
    }
}

impl Backend for SessionBackend {
    fn snapshot(&self) -> AppState {
        let mut state = (self.poll)();
        overlay_controls(&mut state, &self.handles, None);
        state
    }
    fn act(&mut self, action: Action) {
        if crate::stream::control::act(&self.handles, &self.stop, action) {
            self.wake();
        }
    }
    fn set_notifier(&mut self, notify: Notifier) {
        // The net wakes the shell on monitor, pending, error, mode and epoch changes.
        self.handles.controls.set_notifier(notify.clone());
        self.notifier = Some(notify);
    }
}

pub struct DevApp {
    pub ui: ui::App,
    pub pacing: super::pacing::Pacing,
    pub stop: Arc<AtomicBool>,
    pub started: Instant,
    pub exit_after: Option<Duration>,
    pub capture: Option<PathBuf>,
    pub has_video: Arc<dyn Fn() -> bool + Send + Sync>,
    /// One-shot measurement boundary while the last shell frame is still live.
    pub before_close: Option<Box<dyn FnOnce()>>,
}

impl ShellApp for DevApp {
    fn frame(&mut self, ui: &mut egui::Ui, info: WindowInfo, out: &mut FrameRequests) {
        self.pacing.begin_frame();
        self.ui.frame(ui, info, out);
        if self.started.elapsed() >= Duration::from_secs(5) && (self.has_video)() {
            if let Some(path) = self.capture.take() {
                out.capture = Some(path);
            }
        }
        if matches!(out.command, Some(WindowCommand::Close))
            || self.stop.load(Ordering::Acquire)
            || self
                .exit_after
                .is_some_and(|after| self.started.elapsed() >= after)
        {
            if let Some(before_close) = self.before_close.take() {
                before_close();
            }
            out.command = Some(WindowCommand::Close);
        }
        self.pacing.mark("ui_frame_return");
    }
}

#[cfg(test)]
mod tests;
