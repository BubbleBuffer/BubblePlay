//! The Win32 side of the access popup: one topmost window per waiting device, all on one thread
//! with its own message loop, so they appear with no BubblePlay window open.
//!
//! A popup is shown without taking the foreground, so typing in the owner's current window is
//! never swallowed. Inside the popup Deny is the default button and has the focus: Enter, Esc
//! and the close button all deny, and only a click or Tab to Allow lets the connection in.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, CreateSolidBrush, DeleteObject, FillRect, GetSysColor, GetSysColorBrush,
    InvalidateRect, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, COLOR_WINDOW, COLOR_WINDOWTEXT,
    HBRUSH, HDC, HFONT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, SetThreadDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

mod popup;
mod procs;
#[cfg(test)]
mod tests;
mod theme;

use procs::{host_proc, popup_proc};

use super::ignore;
use super::model::{popup_origin, Answer, Change, Prompts, DEFAULT_ANSWER};
use crate::devices_ui_api::{DevicesCommand, DevicesEvent};
use crate::devices_window::{
    colorref, message_font_logfont, register_class, wide, FontKind, RGB_DUVET, RGB_INK, RGB_MILK,
};

const CLIENT_W: i32 = 360;
const CLIENT_H: i32 = 140;
const MARGIN: i32 = 16;
const GAP: i32 = 8;
const ID_NAME: i32 = 101;
const ID_COUNT: i32 = 102;
const ID_ALLOW: i32 = 103;
const ID_DENY: i32 = 104;
const TIMER_ID: usize = 1;
const TICK_MS: u32 = 250;
const WM_APP_EVENT: u32 = WM_APP + 1;
const POPUP_STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0);
const POPUP_EX_STYLE: WINDOW_EX_STYLE =
    WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_DLGMODALFRAME.0);
const SS_NOPREFIX_: u32 = 0x80;
const SS_ENDELLIPSIS_: u32 = 0x4000;
const BS_PUSHBUTTON_: u32 = 0x0;
const BS_DEFPUSHBUTTON_: u32 = 0x1;
/// Far off every monitor, for the test harness.
const OFFSCREEN_WORK: [i32; 4] = [-31_000, -30_000, -29_000, -28_800];

/// Where a control sits, in 96-dpi client pixels: `[x, y, width, height]`.
fn place(id: i32) -> [i32; 4] {
    match id {
        ID_NAME => [20, 18, 320, 28],
        ID_COUNT => [20, 56, 320, 20],
        ID_ALLOW => [140, 92, 100, 32],
        _ => [250, 92, 100, 32],
    }
}

/// Host to window thread: events in a queue, a wake-up message to the hidden window.
pub(super) struct Shared {
    pub(super) commands: Sender<DevicesCommand>,
    pub(super) queue: Mutex<VecDeque<DevicesEvent>>,
    pub(super) hidden: AtomicIsize,
}

impl Shared {
    pub(super) fn new(commands: Sender<DevicesCommand>) -> Self {
        Self {
            commands,
            queue: Mutex::new(VecDeque::new()),
            hidden: AtomicIsize::new(0),
        }
    }

    pub(super) fn push(&self, event: DevicesEvent) {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push_back(event);
        let hidden = self.hidden.load(Ordering::Acquire);
        if hidden != 0 {
            // SAFETY: posting to a window of another thread is allowed; a dead handle just fails.
            ignore(unsafe {
                PostMessageW(
                    Some(HWND(hidden as *mut _)),
                    WM_APP_EVENT,
                    WPARAM(0),
                    LPARAM(0),
                )
            });
        }
    }
}

struct Popup {
    id: String,
    hwnd: HWND,
}

/// The popup thread's state. It lives on that thread's stack; the window procedures reach it
/// through the windows' user data.
pub(super) struct Ui {
    shared: Arc<Shared>,
    pub(super) model: RefCell<Prompts>,
    popups: RefCell<Vec<Popup>>,
    hidden: Cell<HWND>,
    dpi: Cell<u32>,
    system_dark: Cell<bool>,
    high_contrast: Cell<bool>,
    /// Test harness: pins the theme.
    pub(super) force_dark: Cell<Option<bool>>,
    fonts: RefCell<HashMap<FontKind, HFONT>>,
    brushes: RefCell<HashMap<(u8, u8, u8), HBRUSH>>,
    /// Test harness: keep the windows far off every monitor and never activate them.
    pub(super) offscreen: Cell<bool>,
}

/// The thread of the popups: creates the hidden window, tells `ready`, then pumps messages.
pub(super) fn prompt_thread(shared: Arc<Shared>, ready: Sender<()>) {
    // SAFETY: everything below is created, pumped and destroyed on this thread; `ui` outlives
    // the message loop and is reached from the window procedures only through user data.
    unsafe {
        ignore(SetThreadDpiAwarenessContext(
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        ));
        let ui = Ui::new(Arc::clone(&shared));
        let Some(hidden) = ui.create_hidden() else {
            tracing::warn!("access popup thread could not create its window");
            ignore(ready.send(()));
            return;
        };
        shared.hidden.store(hidden.0 as isize, Ordering::Release);
        ignore(ready.send(()));
        ui.apply_pending();
        ui.pump();
        shared.hidden.store(0, Ordering::Release);
        ui.release_resources();
    }
}

impl Ui {
    pub(super) fn new(shared: Arc<Shared>) -> Self {
        let ui = Self {
            shared,
            model: RefCell::new(Prompts::default()),
            popups: RefCell::default(),
            hidden: Cell::new(HWND::default()),
            dpi: Cell::new(96),
            system_dark: Cell::new(false),
            high_contrast: Cell::new(false),
            force_dark: Cell::new(None),
            fonts: RefCell::default(),
            brushes: RefCell::default(),
            offscreen: Cell::new(false),
        };
        // SAFETY: plain system queries.
        unsafe {
            ui.dpi.set(GetDpiForSystem().max(96));
            ui.detect_theme();
            ui.make_fonts();
        }
        ui
    }

    fn px(&self, value: i32) -> i32 {
        (i64::from(value) * i64::from(self.dpi.get()) / 96) as i32
    }

    fn dark(&self) -> bool {
        !self.high_contrast.get()
            && self
                .force_dark
                .get()
                .unwrap_or_else(|| self.system_dark.get())
    }

    pub(super) unsafe fn create_hidden(&self) -> Option<HWND> {
        let instance: HINSTANCE = GetModuleHandleW(PCWSTR::null()).ok()?.into();
        if !register_class(w!("BubblePlayAccessPromptHost"), host_proc, instance)
            || !register_class(w!("BubblePlayAccessPrompt"), popup_proc, instance)
        {
            return None;
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BubblePlayAccessPromptHost"),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            Some(self as *const Ui as *const _),
        )
        .ok()?;
        self.hidden.set(hwnd);
        Some(hwnd)
    }

    fn font(&self, kind: FontKind) -> WPARAM {
        let handle = self.fonts.borrow().get(&kind).copied().unwrap_or_default();
        WPARAM(handle.0 as usize)
    }

    /// Takes the events the host queued and applies them.
    pub(super) unsafe fn apply_pending(&self) {
        let events: Vec<DevicesEvent> = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .drain(..)
            .collect();
        for event in events {
            self.handle(event);
        }
    }

    /// One host event: open, refresh or close the popup it names.
    pub(super) unsafe fn handle(&self, event: DevicesEvent) {
        let change = self.model.borrow_mut().apply(event);
        match change {
            Some(Change::Opened(id)) => {
                self.open_popup(&id);
                ignore(SetTimer(Some(self.hidden.get()), TIMER_ID, TICK_MS, None));
            }
            Some(Change::Refreshed(id)) => self.refresh_popup(&id),
            Some(Change::Closed(id)) => self.close_popup(&id),
            None => {}
        }
    }

    /// The countdown: refreshes the text, closes the popups whose time is up.
    pub(super) unsafe fn tick(&self, now: SystemTime) {
        let ended = self.model.borrow_mut().tick(now);
        for id in ended {
            self.close_popup(&id);
        }
        let ids: Vec<String> = self.popups.borrow().iter().map(|p| p.id.clone()).collect();
        for id in ids {
            self.refresh_popup_at(&id, now);
        }
    }

    pub(super) fn popup_handles(&self) -> Vec<(String, HWND)> {
        self.popups
            .borrow()
            .iter()
            .map(|popup| (popup.id.clone(), popup.hwnd))
            .collect()
    }

    fn id_of(&self, hwnd: HWND) -> Option<String> {
        self.popups
            .borrow()
            .iter()
            .find(|popup| popup.hwnd == hwnd)
            .map(|popup| popup.id.clone())
    }

    unsafe fn focus_deny(&self, hwnd: HWND) {
        if let Ok(deny) = GetDlgItem(Some(hwnd), ID_DENY) {
            ignore(SetFocus(Some(deny)));
        }
    }

    unsafe fn refresh_popup(&self, id: &str) {
        self.refresh_popup_at(id, SystemTime::now());
    }

    /// Name and countdown text, written only when they changed.
    unsafe fn refresh_popup_at(&self, id: &str, now: SystemTime) {
        let Some(hwnd) = self
            .popups
            .borrow()
            .iter()
            .find(|popup| popup.id == id)
            .map(|popup| popup.hwnd)
        else {
            return;
        };
        let (name, count) = {
            let model = self.model.borrow();
            (model.name_text(id), model.countdown_text(id, now))
        };
        for (control, text) in [(ID_NAME, name), (ID_COUNT, count)] {
            let Ok(child) = GetDlgItem(Some(hwnd), control) else {
                continue;
            };
            let mut current = [0u16; 256];
            let length = GetWindowTextW(child, &mut current) as usize;
            if String::from_utf16_lossy(&current[..length]) != text {
                let wide_text = wide(&text);
                ignore(SetWindowTextW(child, PCWSTR(wide_text.as_ptr())));
            }
        }
    }

    pub(super) unsafe fn close_popup(&self, id: &str) {
        let hwnd = {
            let mut popups = self.popups.borrow_mut();
            let at = popups.iter().position(|popup| popup.id == id);
            at.map(|at| popups.remove(at).hwnd)
        };
        if let Some(hwnd) = hwnd {
            ignore(DestroyWindow(hwnd));
        }
        if self.model.borrow().is_empty() {
            ignore(KillTimer(Some(self.hidden.get()), TIMER_ID));
        }
    }

    /// Allow or Deny from a button, Enter, Esc or the close button.
    pub(super) unsafe fn answer(&self, hwnd: HWND, answer: Answer) {
        let Some(id) = self.id_of(hwnd) else { return };
        let command = self.model.borrow_mut().answer(&id, answer);
        if let Some(command) = command {
            ignore(self.shared.commands.send(command));
        }
        self.close_popup(&id);
    }

    unsafe fn on_theme_changed(&self) {
        self.detect_theme();
        for (_, popup) in self.popup_handles() {
            self.apply_theme(popup);
        }
    }

    /// Runs the message loop until the hidden window is destroyed. Keyboard messages try each
    /// popup as a dialog first, which gives Tab, Enter and Esc.
    unsafe fn pump(&self) {
        let mut msg = MSG::default();
        loop {
            let status = GetMessageW(&mut msg, None, 0, 0).0;
            if status == -1 || status == 0 {
                break;
            }
            let handled = self
                .popup_handles()
                .iter()
                .any(|(_, popup)| IsDialogMessageW(*popup, &msg).as_bool());
            if !handled {
                ignore(TranslateMessage(&msg));
                DispatchMessageW(&msg);
            }
        }
    }
}
