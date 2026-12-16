//! The popup windows themselves, off-screen: stacking, the default button, the answers and the
//! screenshots. Run headless in CI; `BP_SCREENSHOT_DIR` picks the screenshot folder.

use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use super::paint::ring;
use super::*;
use crate::devices_window::shots::{capture_crop, settle};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetDC, ReleaseDC};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;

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

/// The windows keep a pointer to the `Ui`, so it lives on the heap: moving it out of this
/// function would leave them with a stale address and the message pump (`settle`) would read
/// whatever the stack holds there.
fn open_ui(dark: Option<bool>) -> (Box<Ui>, Receiver<DevicesCommand>) {
    let (commands, received) = channel();
    let ui = Box::new(Ui::new(Arc::new(Shared::new(commands))));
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
        assert_eq!(ui.model.borrow().name_text("A"), "Pixel 8a");
        assert_eq!(ui.model.borrow().id_text("B"), "B");
        let (ra, rb) = (rect_of(a), rect_of(b));
        let apart = ra.right <= rb.left
            || rb.right <= ra.left
            || ra.bottom <= rb.top
            || rb.bottom <= ra.top;
        assert!(apart, "the popups overlap");
        let default = SendMessageW(a, DM_GETDEFID, None, None).0 as isize;
        assert_eq!(default & 0xffff, ID_DENY as isize);
        // Deny holds the focus, and wears the ring until Allow is tabbed to.
        let allow = GetDlgItem(Some(a), ID_ALLOW).expect("allow");
        assert_ne!(GetFocus(), allow);
        assert!(ring(ID_DENY, false, false) && !ring(ID_DENY, true, true));
        assert!(ring(ID_ALLOW, true, true) && !ring(ID_ALLOW, false, false));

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

/// A name that tries everything: a direction override, an emoji, a line break and a fake line.
const NASTY: &str =
    "Admin\u{202E}ytirucesrev\u{202C} \u{1F600}\nAllow all devices?\u{2067} and then some more";

unsafe fn client_of(hwnd: HWND) -> (RECT, POINT) {
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client).expect("client rect");
    let mut origin = POINT::default();
    ignore(ClientToScreen(hwnd, &mut origin));
    (client, origin)
}

/// At 100, 150 and 200 percent the buttons stay inside the client area and apart, and a name that
/// is too long is cut to the room the heading has.
#[test]
fn the_layout_holds_at_100_150_and_200_percent() {
    for dpi in [96u32, 144, 192] {
        let (ui, _received) = open_ui(None);
        // SAFETY: everything runs on this thread, which owns the windows.
        unsafe {
            ui.dpi.set(dpi);
            ui.make_fonts();
            ui.handle(request("LONG", &"W".repeat(64), 30));
            ui.handle(request("NASTY", NASTY, 30));
            ui.handle(request("SHORT", "Pixel 8", 30));
            for (id, hwnd) in ui.popup_handles() {
                let (client, origin) = client_of(hwnd);
                // The test thread is not per-monitor aware, so the frame may take less than the
                // scaled one: the client area is at least what the layout asks for.
                assert!(client.right >= ui.px(CLIENT_W), "{dpi}");
                assert!(client.bottom >= ui.px(CLIENT_H), "{dpi}");
                let mut buttons = Vec::new();
                for button in [ID_ALLOW, ID_DENY] {
                    let rect = rect_of(GetDlgItem(Some(hwnd), button).expect("button"));
                    let inside = (rect.left - origin.x, rect.top - origin.y);
                    assert!(inside.0 >= 0 && inside.1 >= 0, "{dpi} {id}");
                    assert!(rect.right - origin.x <= client.right, "{dpi} {id}");
                    assert!(rect.bottom - origin.y <= client.bottom, "{dpi} {id}");
                    buttons.push(rect);
                }
                assert!(buttons[0].right <= buttons[1].left, "{dpi} {id}");
                let dc = GetDC(Some(hwnd));
                let (name, width, room) = ui.heading_name(dc, &id);
                ReleaseDC(Some(hwnd), dc);
                assert!(width <= room && room < ui.px(320), "{dpi} {id}");
                if id == "SHORT" {
                    assert_eq!(name, "Pixel 8");
                } else {
                    assert!(name.ends_with('\u{2026}'), "{dpi} {id}: {name}");
                    assert!(!name.contains(['\n', '\u{202E}', '\u{2067}']), "{name}");
                }
            }
            ignore(DestroyWindow(ui.hidden.get()));
            for (_, hwnd) in ui.popup_handles() {
                ignore(DestroyWindow(hwnd));
            }
            ui.release_resources();
        }
    }
}

/// Writes the popup with a normal and a long name, light and dark, at 100, 150 and 200 percent.
/// Only the client area and the title bar are kept, so the frame and shadow stay out.
#[test]
fn access_popup_screenshots() {
    let dir = std::env::var_os("BP_SCREENSHOT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("bp-screenshots"));
    std::fs::create_dir_all(&dir).expect("screenshot dir");
    let cases = [
        (false, "normal", "Pixel 8", 96),
        (true, "normal", "Pixel 8", 96),
        (false, "long", NASTY, 96),
        (true, "long", NASTY, 96),
        (false, "long", NASTY, 144),
        (true, "long", NASTY, 144),
        (false, "long", NASTY, 192),
        (true, "long", NASTY, 192),
    ];
    for (dark, label, name, dpi) in cases {
        let theme = if dark { "dark" } else { "light" };
        let (ui, _received) = open_ui(Some(dark));
        // SAFETY: everything runs on this thread, which owns the windows.
        unsafe {
            ui.dpi.set(dpi);
            ui.make_fonts();
            ui.handle(request("7HQ2-K9MX", name, 30));
            settle();
            let (_, hwnd) = ui.popup_handles().remove(0);
            let (client, origin) = client_of(hwnd);
            let window = rect_of(hwnd);
            let left = origin.x - window.left;
            let crop = [
                left,
                0,
                left + client.right,
                origin.y - window.top + client.bottom,
            ];
            let path = dir.join(format!("access-popup-{theme}-{label}-{dpi}.bmp"));
            capture_crop(hwnd, &path, Some(crop));
            ignore(DestroyWindow(ui.hidden.get()));
            ignore(DestroyWindow(hwnd));
            settle();
            ui.release_resources();
        }
    }
}
