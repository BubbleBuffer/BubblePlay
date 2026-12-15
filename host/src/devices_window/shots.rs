//! Screenshot harness and z-order test of the Devices window, split out of the main file to keep
//! it short. The screenshot test renders off-screen; see its comment.

use super::tests::{fixture_uri, info, row, waiting};
use super::*;

// -----------------------------------------------------------------------------------------
// Screenshot harness: `devices_window_screenshots`, run through win-check with
// `-- --ignored` and BP_SCREENSHOT_DIR set. The windows are created far outside every
// monitor with tool-window and no-activate styles, are never activated, and are captured
// with PrintWindow(PW_RENDERFULLCONTENT) into memory bitmaps. That copies what DWM composes,
// so sibling clipping shows up as it does on screen (WM_PRINT painted every child in turn
// and hid z-order bugs).
// -----------------------------------------------------------------------------------------

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> i32;
}

const PW_RENDERFULLCONTENT: u32 = 0x2;

use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, RedrawWindow, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW,
};

fn rfc3339_ago(secs: i64) -> String {
    let total = now_unix() - secs;
    let days = total.div_euclid(86_400);
    let rest = total.rem_euclid(86_400);
    // Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Writes a 32-bit BMP of `window` by asking it to paint itself into a memory bitmap.
pub(crate) unsafe fn capture(window: HWND, path: &std::path::Path) {
    capture_crop(window, path, None);
}

/// Like [`capture`], keeping only `crop` (`[left, top, right, bottom]`, window pixels), which
/// leaves the frame and shadow out of the picture.
pub(crate) unsafe fn capture_crop(window: HWND, path: &std::path::Path, crop: Option<[i32; 4]>) {
    let mut rect = RECT::default();
    GetWindowRect(window, &mut rect).expect("window rect");
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    let screen = GetDC(None);
    let dc = CreateCompatibleDC(Some(screen));
    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let info = BITMAPINFO {
        bmiHeader: header,
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let bitmap =
        CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).expect("dib section");
    let old = SelectObject(dc, HGDIOBJ(bitmap.0));
    // Repaint everything now and let DWM compose a frame, so its copy is current.
    let _ = RedrawWindow(
        Some(window),
        None,
        None,
        RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW | RDW_FRAME,
    );
    settle();
    let _ = windows::Win32::Graphics::Dwm::DwmFlush();
    assert!(
        PrintWindow(window, dc, PW_RENDERFULLCONTENT) != 0,
        "PrintWindow failed"
    );
    let size = (width * height * 4) as usize;
    let pixels = std::slice::from_raw_parts(bits as *const u8, size).to_vec();
    SelectObject(dc, old);
    let _ = DeleteObject(bitmap.into());
    let _ = DeleteDC(dc);
    ReleaseDC(None, screen);
    let [left, top, right, bottom] = crop.unwrap_or([0, 0, width, height]);
    let (out_width, out_height) = (right - left, bottom - top);
    let out_size = (out_width * out_height * 4) as usize;
    let mut file = Vec::with_capacity(54 + out_size);
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&((54 + out_size) as u32).to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&54u32.to_le_bytes());
    file.extend_from_slice(&40u32.to_le_bytes());
    file.extend_from_slice(&out_width.to_le_bytes());
    file.extend_from_slice(&out_height.to_le_bytes()); // positive: rows are written bottom-up
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&32u16.to_le_bytes());
    file.extend_from_slice(&[0; 24]);
    let rows = pixels
        .chunks(width as usize * 4)
        .skip(top as usize)
        .take(out_height as usize);
    for row in rows.rev() {
        file.extend_from_slice(&row[left as usize * 4..right as usize * 4]);
    }
    std::fs::write(path, file).expect("write bmp");
}

pub(crate) unsafe fn settle() {
    let mut msg = MSG::default();
    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

/// Stacking layer of a main-window child: a child may only sit above an overlapping sibling
/// of the same or a lower layer.
fn z_layer(id: i32) -> u8 {
    match Ctl::from_id(id) {
        Some(Ctl::Band | Ctl::ListFrame) => 0,
        Some(Ctl::LvHead) => 1,
        _ if id == ROWS_ID => 2,
        _ => 3,
    }
}

/// Every overlapping pair of children, on every page, stacks by layer. With
/// WS_CLIPSIBLINGS a background above a label hides the label on screen.
#[test]
fn background_controls_sit_below_what_they_overlap() {
    let (commands, _unused) = std::sync::mpsc::channel();
    let shared = Arc::new(Shared {
        info: info(true),
        commands,
        inner: Mutex::new(Inner {
            slot: Slot::Closed,
            queue: VecDeque::new(),
        }),
    });
    let rows = vec![row("B7QK-2M9X-H4PD-R8TN", "Pixel 8", None, true)];
    let request = || DevicesEvent::PairRequest {
        id: "B7QK-2M9X-H4PD-R8TN".into(),
        name: "Pixel 8".into(),
        sas_display: "482 913".into(),
    };
    let wait = || waiting(Duration::from_secs(272));
    let pages: Vec<(Page, Vec<DevicesEvent>)> = vec![
        (Page::List, vec![DevicesEvent::List(rows.clone())]),
        (Page::List, vec![DevicesEvent::List(vec![])]),
        (Page::Waiting, vec![wait()]),
        (Page::Expired, vec![wait(), DevicesEvent::PairExpired]),
        (Page::Stopped, vec![wait(), DevicesEvent::PairStopped]),
        (Page::Failed, vec![wait(), DevicesEvent::PairFailed]),
        (Page::Request, vec![wait(), request()]),
    ];
    // SAFETY: the window is created, never shown, inspected and destroyed on this thread.
    unsafe {
        let ui = Ui::new(Arc::clone(&shared));
        ui.offscreen.set(true);
        let window = ui.create().expect("window");
        for (page, events) in pages {
            for event in events {
                ui.model.borrow_mut().apply(event);
            }
            ui.sync();
            settle();
            assert_eq!(ui.model.borrow().page(), page);
            // GW_CHILD is the top of the sibling z-order; GW_HWNDNEXT walks down.
            let mut stack: Vec<(i32, RECT)> = Vec::new();
            let mut child = GetWindow(window, GW_CHILD).ok();
            while let Some(handle) = child {
                let mut rect = RECT::default();
                GetWindowRect(handle, &mut rect).expect("child rect");
                stack.push((GetDlgCtrlID(handle), rect));
                child = GetWindow(handle, GW_HWNDNEXT).ok();
            }
            assert_eq!(stack.len(), ALL_CTLS.len() + 1, "{page:?}");
            for (above, (upper, a)) in stack.iter().enumerate() {
                for (lower, b) in &stack[above + 1..] {
                    let overlap = a.left < b.right
                        && b.left < a.right
                        && a.top < b.bottom
                        && b.top < a.bottom;
                    assert!(
                        !overlap || z_layer(*upper) >= z_layer(*lower),
                        "{page:?}: {:?} ({upper}) is above {:?} ({lower}) and covers it",
                        Ctl::from_id(*upper),
                        Ctl::from_id(*lower),
                    );
                }
            }
        }
        let _ = DestroyWindow(window);
        settle();
        ui.release_resources();
    }
}

#[test]
#[ignore = "renders off-screen; run through win-check with BP_SCREENSHOT_DIR"]
fn devices_window_screenshots() {
    let dir = std::path::PathBuf::from(
        std::env::var("BP_SCREENSHOT_DIR").expect("BP_SCREENSHOT_DIR is set"),
    );
    std::fs::create_dir_all(&dir).expect("screenshot dir");
    let (commands, _unused) = std::sync::mpsc::channel();
    let shared = Arc::new(Shared {
        info: info(true),
        commands,
        inner: Mutex::new(Inner {
            slot: Slot::Closed,
            queue: VecDeque::new(),
        }),
    });
    let uri = fixture_uri();
    let rows = || {
        vec![
            row("B7QK-2M9X-H4PD-R8TN", "Pixel 8", None, true),
            row(
                "3FWD-8NCH-QX2J-V6LA",
                "Work laptop",
                Some(&rfc3339_ago(26 * 3600)),
                false,
            ),
            row(
                "M2ZT-5PRE-9KGY-C4HW",
                "",
                Some(&rfc3339_ago(34 * 86_400)),
                false,
            ),
        ]
    };
    let waiting = || DevicesEvent::PairWaiting {
        code_display: "70Q1K-9MXR1".into(),
        qr_uri: uri.clone(),
        pc_id: "7HQ2-K9MX-4RTD-P0ZB".into(),
        expires_at: SystemTime::now() + Duration::from_secs(272),
    };
    let request = |name: &str| DevicesEvent::PairRequest {
        id: "B7QK-2M9X-H4PD-R8TN".into(),
        name: name.into(),
        sas_display: "482 913".into(),
    };
    // SAFETY: the whole harness runs on this one thread, which owns every window it makes.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let ui = Ui::new(Arc::clone(&shared));
        ui.offscreen.set(true);
        let window = ui.create().expect("window");
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        let shot = |ui: &Ui, name: &str, events: Vec<DevicesEvent>| {
            for event in events {
                ui.model.borrow_mut().apply(event);
            }
            ui.sync();
            settle();
            capture(ui.hwnd.get(), &dir.join(format!("{name}.bmp")));
        };
        shot(&ui, "01-list-online", vec![DevicesEvent::List(rows())]);
        ui.model.borrow_mut().set_relay_online(false);
        shot(&ui, "02-list-offline", vec![]);
        ui.model.borrow_mut().set_relay_online(true);
        shot(&ui, "03-list-empty", vec![DevicesEvent::List(vec![])]);
        shot(&ui, "04-revoke-list", vec![DevicesEvent::List(rows())]);
        ui.ask_revoke(0);
        settle();
        capture(ui.confirm.get(), &dir.join("04b-revoke-dialog.bmp"));
        ui.close_confirm();
        settle();
        shot(&ui, "05-pair-waiting", vec![waiting()]);
        shot(&ui, "06-pair-expired", vec![DevicesEvent::PairExpired]);
        shot(
            &ui,
            "07-pair-stopped",
            vec![waiting(), DevicesEvent::PairStopped],
        );
        shot(&ui, "08-pair-request", vec![waiting(), request("Pixel 8")]);
        shot(
            &ui,
            "09-pair-done",
            vec![DevicesEvent::PairDone {
                id: "B7QK-2M9X-H4PD-R8TN".into(),
                name: "Pixel 8".into(),
            }],
        );
        shot(
            &ui,
            "10-pair-denied",
            vec![waiting(), request("Pixel 8"), DevicesEvent::PairDenied],
        );
        shot(
            &ui,
            "11-save-error",
            vec![DevicesEvent::SaveError("disk full".into())],
        );
        shot(&ui, "12-pair-request-unnamed", vec![waiting(), request("")]);
        shot(
            &ui,
            "13-pair-failed",
            vec![waiting(), DevicesEvent::PairFailed],
        );
        let _ = DestroyWindow(window);
        settle();
        ui.release_resources();
    }
}
