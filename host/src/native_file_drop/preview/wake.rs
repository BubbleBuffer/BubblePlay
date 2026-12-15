//! The thread that keeps the provisional drag moving and ends it when asked.

use super::*;

/// What the wake thread remembers between its 30 ms ticks.
pub(super) struct WakeLoop {
    pub(super) state: Arc<PreviewState>,
    pub(super) native: u32,
    pub(super) last_point: POINT,
    pub(super) down_owned: bool,
    pub(super) cancel_since: Option<Instant>,
}
impl WakeLoop {
    /// One tick; false when the loop must end.
    pub(super) fn tick(&mut self) -> bool {
        if self.state.expired() {
            self.state.fail("drop-preview-timeout");
        }
        let cancelled = self.state.cancelled.load(Ordering::Acquire);
        if cancelled && self.cancel_since.is_none() {
            self.cancel_since = Some(Instant::now());
        }
        if self
            .cancel_since
            .is_some_and(|at: Instant| at.elapsed() >= CANCEL_BARRIER)
        {
            tracing::warn!("native hover preview did not end after cancel; quitting its loop");
            unsafe {
                PostThreadMessageW(self.native, WM_QUIT, WPARAM(0), LPARAM(0)).ok();
            }
            return false;
        }
        unsafe {
            if cancelled {
                self.wind_down();
            } else {
                self.drive();
            }
        }
        true
    }
    /// After a cancel: release the button this operation holds, then keep the cursor moving so
    /// the drag loop sees the cancel.
    unsafe fn wind_down(&mut self) {
        if self.down_owned {
            if send_preview_mouse(MOUSEEVENTF_LEFTUP) {
                self.down_owned = false;
            }
        } else {
            send_preview_mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_MOVE_NOCOALESCE);
        }
    }
    unsafe fn drive(&mut self) {
        if !crate::clipboard::input_desktop_is_default() {
            self.state.fail("drop-preview-unavailable");
            return;
        }
        let mut cursor = POINT::default();
        if GetCursorPos(&mut cursor).is_err()
            || cursor.x != self.last_point.x
            || cursor.y != self.last_point.y
        {
            self.state.fail("drop-preview-local-input");
            return;
        }
        if !self.capture_is_ours() {
            send_preview_mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_MOVE_NOCOALESCE);
            return;
        }
        if !self.down_owned {
            self.press();
            return;
        }
        // Never press or relocate over local input. Ignore only the
        // LEFT state this operation deliberately owns.
        if (1..=255).any(|key| key != VK_LBUTTON.0 as i32 && GetAsyncKeyState(key) < 0)
            || GetAsyncKeyState(VK_LBUTTON.0 as i32) >= 0
        {
            self.state.fail("drop-preview-local-input");
            return;
        }
        let target = self
            .state
            .update
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .point;
        if target.x != self.last_point.x || target.y != self.last_point.y {
            if SetCursorPos(target.x, target.y).is_err() {
                self.state.fail("drop-preview-unavailable");
                return;
            }
            self.last_point = target;
        }
        send_preview_mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_MOVE_NOCOALESCE);
    }
    /// The drag loop on the preview thread holds the mouse capture.
    unsafe fn capture_is_ours(&self) -> bool {
        let mut gui = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..GUITHREADINFO::default()
        };
        GetGUIThreadInfo(self.native, &mut gui).ok();
        let mut process = 0;
        let owner = GetWindowThreadProcessId(gui.hwndCapture, Some(&mut process));
        !gui.hwndCapture.0.is_null() && owner == self.native && process == std::process::id()
    }
    unsafe fn press(&mut self) {
        if (1..=255).any(|key| GetAsyncKeyState(key) < 0) {
            self.state.fail("drop-preview-input-busy");
            return;
        }
        self.down_owned = send_preview_mouse(MOUSEEVENTF_LEFTDOWN);
        if !self.down_owned {
            self.state.fail("drop-preview-unavailable");
        }
    }
}
pub(super) unsafe fn send_preview_mouse(
    flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS,
) -> bool {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..MOUSEINPUT::default()
            },
        },
    };
    SendInput(&[input], size_of::<INPUT>() as i32) == 1
}
