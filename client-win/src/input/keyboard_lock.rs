//! Keyboard lock, the browser's fullscreen keyboard capture.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS};

use super::geometry::fills_monitor;
use super::{KeyboardHook, Mode, SessionInput};

impl SessionInput {
    /// Game mode: the keyboard hook, raw mouse input and the cursor clip, once the video is captured.
    pub(super) fn capture_game(&mut self, hwnd: HWND) {
        if self.state.mode == Mode::Game && self.state.captured() && self.hook.is_none() {
            let setup = (|| -> anyhow::Result<()> {
                self.hook = Some(KeyboardHook::install(
                    hwnd,
                    self.wake.clone(),
                    self.stop.clone(),
                    self.link.ready_signal(),
                )?);
                let devices = [RAWINPUTDEVICE {
                    usUsagePage: 1,
                    usUsage: 2,
                    dwFlags: RAWINPUTDEVICE_FLAGS(0),
                    hwndTarget: hwnd,
                }];
                unsafe {
                    RegisterRawInputDevices(
                        &devices,
                        std::mem::size_of::<RAWINPUTDEVICE>() as u32,
                    )?;
                }
                self.raw = true;
                self.clip(hwnd)?;
                Ok(())
            })();
            if let Err(error) = setup {
                self.error = Some(format!("capture: {error:#}"));
                self.state.requested = false;
                self.state.reason = "capture-error";
                self.release();
            }
        }
        self.keyboard_lock(hwnd);
    }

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
