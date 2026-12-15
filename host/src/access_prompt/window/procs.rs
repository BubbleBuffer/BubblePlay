use super::*;

unsafe fn ui_from(hwnd: HWND, message: u32, lp: LPARAM) -> *const Ui {
    if message == WM_NCCREATE {
        let create = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Ui
}

pub(super) unsafe extern "system" fn host_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let ptr = ui_from(hwnd, message, lp);
    if !ptr.is_null() {
        let ui = &*ptr;
        match message {
            WM_APP_EVENT => {
                ui.apply_pending();
                return LRESULT(0);
            }
            WM_TIMER => {
                ui.tick(SystemTime::now());
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, message, wp, lp)
}

pub(super) unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let ptr = ui_from(hwnd, message, lp);
    if !ptr.is_null() {
        let ui = &*ptr;
        match message {
            WM_COMMAND => {
                let id = (wp.0 & 0xffff) as i32;
                let notify = ((wp.0 >> 16) & 0xffff) as u32;
                if id == ID_ALLOW && notify == BN_CLICKED {
                    ui.answer(hwnd, Answer::Allow);
                } else if notify == BN_SETFOCUS || notify == BN_KILLFOCUS {
                    // The ring follows the focus: both buttons look again.
                    for button in [ID_ALLOW, ID_DENY] {
                        if let Ok(child) = GetDlgItem(Some(hwnd), button) {
                            ignore(InvalidateRect(Some(child), None, false));
                        }
                    }
                } else if (id == ID_DENY && notify == BN_CLICKED)
                    || id == IDCANCEL.0
                    || id == IDOK.0
                {
                    ui.answer(hwnd, DEFAULT_ANSWER);
                }
                return LRESULT(0);
            }
            DM_GETDEFID => {
                return LRESULT(((DC_HASDEFID as isize) << 16) | ID_DENY as isize);
            }
            WM_CLOSE => {
                ui.answer(hwnd, DEFAULT_ANSWER);
                return LRESULT(0);
            }
            WM_SETFOCUS => {
                ui.focus_deny(hwnd);
                return LRESULT(0);
            }
            // The paint covers the whole client area, so there is nothing to erase.
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                ui.paint(hwnd);
                return LRESULT(0);
            }
            WM_DRAWITEM => {
                ui.draw_button(&*(lp.0 as *const DRAWITEMSTRUCT));
                return LRESULT(1);
            }
            WM_DPICHANGED => {
                ui.on_dpi_changed(hwnd, ((wp.0 >> 16) & 0xffff) as u32, *(lp.0 as *const RECT));
                return LRESULT(0);
            }
            WM_SYSCOLORCHANGE | WM_SETTINGCHANGE => {
                ui.on_theme_changed();
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, message, wp, lp)
}
