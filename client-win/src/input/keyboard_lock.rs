//! Keyboard lock, the browser's fullscreen keyboard capture.

use windows::Win32::Foundation::HWND;

use super::geometry::fills_monitor;
use super::{KeyboardHook, Mode, SessionInput};

impl SessionInput {
    /// Keyboard lock: in Work mode, with the video focused and the window filling its monitor,
    /// the keyboard hook takes the system shortcuts (Win, Alt+Tab) for the remote PC, as the
    /// browser's keyboard lock does in fullscreen. Game mode installs its own hook above.
    pub(super) fn keyboard_lock(&mut self, hwnd: HWND) {
        if self.state.mode != Mode::Work {
            return;
        }
        let wanted = self.state.captured() && self.prefs.keyboard_lock() && fills_monitor(hwnd);
        if !wanted && self.hook.is_some() {
            self.release();
        } else if wanted && self.hook.is_none() {
            match KeyboardHook::install(
                hwnd,
                self.wake.clone(),
                self.stop.clone(),
                self.link.ready_signal(),
            ) {
                Ok(hook) => self.hook = Some(hook),
                Err(error) => self.error = Some(format!("keyboard lock: {error:#}")),
            }
        }
    }
}
