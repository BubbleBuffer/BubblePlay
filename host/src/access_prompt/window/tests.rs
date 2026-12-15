//! The popup windows themselves, off-screen: stacking, the default button, the answers and the
//! screenshots. Run headless in CI; `BP_SCREENSHOT_DIR` picks the screenshot folder.

use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use super::*;
use crate::devices_window::shots::{capture, settle};

fn request(id: &str, name: &str, secs: u64) -> DevicesEvent {
    DevicesEvent::AccessRequest {
        id: id.into(),
        name: name.into(),
        expires_at: SystemTime::now() + Duration::from_secs(secs),
    }
}

fn ended(id: &str) -> DevicesEvent {
    DevicesEvent::AccessEnded { id: id.into() }
}

fn open_ui(dark: Option<bool>) -> (Ui, Receiver<DevicesCommand>) {
    let (commands, received) = channel();
    let ui = Ui::new(Arc::new(Shared::new(commands)));
    ui.offscreen.set(true);
    ui.force_dark.set(dark);
    // SAFETY: the windows are created and destroyed on this thread.
    unsafe { ui.create_hidden().expect("hidden window") };
    (ui, received)
}

unsafe fn rect_of(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect).expect("window rect");
    rect
}

unsafe fn text_of(hwnd: HWND, id: i32) -> String {
    let child = GetDlgItem(Some(hwnd), id).expect("control");
    let mut text = [0u16; 128];
    let length = GetWindowTextW(child, &mut text) as usize;
    String::from_utf16_lossy(&text[..length])
}

unsafe fn press(hwnd: HWND, id: i32) {
    let button = GetDlgItem(Some(hwnd), id).expect("button");
    ignore(SendMessageW(button, BM_CLICK, None, None));
}

/// One popup per device that never stack on each other, Deny as the default, and every way out
/// sends its own command, or none when the host ended the request or the time ran out.
#[test]
fn popups_stack_apart_default_to_deny_and_answer_once() {
    let (ui, received) = open_ui(None);
    // SAFETY: everything runs on this thread, which owns the windows.
    unsafe {
        ui.handle(request("A", "Pixel 8", 30));
        ui.handle(request("B", "Work laptop", 30));
        ui.handle(request("A", "Pixel 8a", 30));
        let popups = ui.popup_handles();
        assert_eq!(popups.len(), 2, "the repeat refreshed, it did not stack");
        let (a, b) = (popups[0].1, popups[1].1);
        assert_eq!(text_of(a, ID_NAME), "Pixel 8a");
        assert_eq!(text_of(b, ID_COUNT), "Expires in 0:30");
        let (ra, rb) = (rect_of(a), rect_of(b));
        let apart = ra.right <= rb.left
            || rb.right <= ra.left
            || ra.bottom <= rb.top
            || rb.bottom <= ra.top;
        assert!(apart, "the popups overlap");
        let default = SendMessageW(a, DM_GETDEFID, None, None).0 as isize;
        assert_eq!(default & 0xffff, ID_DENY as isize);

        press(a, ID_ALLOW);
        assert_eq!(
            received.try_recv().expect("allow"),
            DevicesCommand::AccessAllow("A".into())
        );
        // The X (WM_CLOSE) denies.
        ignore(SendMessageW(b, WM_CLOSE, None, None));
        assert_eq!(
            received.try_recv().expect("deny"),
            DevicesCommand::AccessDeny("B".into())
        );
        assert!(ui.popup_handles().is_empty());

        // Esc (IDCANCEL) denies; the host ending the request closes without an answer.
        ui.handle(request("C", "Pixel 8", 30));
        let c = ui.popup_handles()[0].1;
        ignore(SendMessageW(
            c,
            WM_COMMAND,
            Some(WPARAM(IDCANCEL.0 as usize)),
            None,
        ));
        assert_eq!(
            received.try_recv().expect("deny"),
            DevicesCommand::AccessDeny("C".into())
        );
        ui.handle(request("D", "Pixel 8", 30));
        ui.handle(ended("D"));
        ui.handle(request("E", "Pixel 8", 30));
        ui.tick(SystemTime::now() + Duration::from_secs(31));
        assert!(ui.popup_handles().is_empty());
        assert!(
            received.try_recv().is_err(),
            "ended and timed out send nothing"
        );
        ignore(DestroyWindow(ui.hidden.get()));
        ui.release_resources();
    }
}

/// Writes the popup, alone and with two others waiting, in light and dark.
#[test]
fn access_popup_screenshots() {
    let dir = std::env::var_os("BP_SCREENSHOT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("bp-screenshots"));
    std::fs::create_dir_all(&dir).expect("screenshot dir");
    for (theme, dark) in [("light", false), ("dark", true)] {
        let (ui, _received) = open_ui(Some(dark));
        // SAFETY: everything runs on this thread, which owns the windows.
        unsafe {
            ui.handle(request("A", "Pixel 8", 30));
            ui.handle(request(
                "B",
                "Work laptop with a rather long device name",
                21,
            ));
            ui.handle(request("C", "", 9));
            settle();
            for (index, (_, hwnd)) in ui.popup_handles().into_iter().enumerate() {
                capture(hwnd, &dir.join(format!("access-popup-{theme}-{index}.bmp")));
            }
            ignore(DestroyWindow(ui.hidden.get()));
            for (_, hwnd) in ui.popup_handles() {
                ignore(DestroyWindow(hwnd));
            }
            settle();
            ui.release_resources();
        }
    }
}
