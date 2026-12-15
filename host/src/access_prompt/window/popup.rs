use super::*;

impl Ui {
    pub(super) unsafe fn open_popup(&self, id: &str) {
        let Some(slot) = self.model.borrow().get(id).map(|prompt| prompt.slot) else {
            return;
        };
        let Ok(instance) = GetModuleHandleW(PCWSTR::null()) else {
            return;
        };
        let instance: HINSTANCE = instance.into();
        let mut frame = RECT {
            left: 0,
            top: 0,
            right: self.px(CLIENT_W),
            bottom: self.px(CLIENT_H),
        };
        ignore(AdjustWindowRectExForDpi(
            &mut frame,
            POPUP_STYLE,
            false,
            POPUP_EX_STYLE,
            self.dpi.get(),
        ));
        let size = (frame.right - frame.left, frame.bottom - frame.top);
        let (x, y) = popup_origin(self.work_area(), size, slot, self.px(MARGIN), self.px(GAP));
        let extra = if self.offscreen.get() {
            WS_EX_NOACTIVATE
        } else {
            WINDOW_EX_STYLE(0)
        };
        let title = wide("BubblePlay \u{2014} Connection request");
        let Ok(hwnd) = CreateWindowExW(
            POPUP_EX_STYLE | extra,
            w!("BubblePlayAccessPrompt"),
            PCWSTR(title.as_ptr()),
            POPUP_STYLE,
            x,
            y,
            size.0,
            size.1,
            None,
            None,
            Some(instance),
            Some(self as *const Ui as *const _),
        ) else {
            tracing::warn!("access popup window could not be created");
            return;
        };
        self.make_controls(hwnd, instance);
        self.popups.borrow_mut().push(Popup {
            id: id.to_owned(),
            hwnd,
        });
        self.apply_theme(hwnd);
        self.refresh_popup(id);
        ignore(ShowWindow(hwnd, SW_SHOWNOACTIVATE));
        self.focus_deny(hwnd);
    }

    unsafe fn make_controls(&self, hwnd: HWND, instance: HINSTANCE) {
        for (control, class, style, label) in [
            (
                ID_NAME,
                w!("STATIC"),
                SS_NOPREFIX_ | SS_ENDELLIPSIS_,
                w!(""),
            ),
            (ID_COUNT, w!("STATIC"), SS_NOPREFIX_, w!("")),
            (
                ID_ALLOW,
                w!("BUTTON"),
                BS_PUSHBUTTON_ | WS_TABSTOP.0,
                w!("Allow"),
            ),
            (
                ID_DENY,
                w!("BUTTON"),
                BS_DEFPUSHBUTTON_ | WS_TABSTOP.0,
                w!("Deny"),
            ),
        ] {
            let [cx, cy, cw, ch] = place(control);
            let child = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                label,
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                self.px(cx),
                self.px(cy),
                self.px(cw),
                self.px(ch),
                Some(hwnd),
                Some(HMENU(control as usize as *mut _)),
                Some(instance),
                None,
            );
            if let Ok(child) = child {
                let kind = match control {
                    ID_NAME => FontKind::Semi20,
                    ID_COUNT => FontKind::Semi13,
                    _ => FontKind::Message,
                };
                ignore(SendMessageW(
                    child,
                    WM_SETFONT,
                    Some(self.font(kind)),
                    Some(LPARAM(1)),
                ));
            }
        }
    }

    pub(super) unsafe fn work_area(&self) -> [i32; 4] {
        if self.offscreen.get() {
            return OFFSCREEN_WORK;
        }
        let mut rect = RECT::default();
        let read = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(std::ptr::addr_of_mut!(rect).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        if read.is_err() || rect.right <= rect.left {
            rect = RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            };
        }
        [rect.left, rect.top, rect.right, rect.bottom]
    }

    pub(super) unsafe fn on_dpi_changed(&self, hwnd: HWND, dpi: u32, suggested: RECT) {
        self.dpi.set(dpi.max(96));
        self.make_fonts();
        ignore(SetWindowPos(
            hwnd,
            None,
            suggested.left,
            suggested.top,
            suggested.right - suggested.left,
            suggested.bottom - suggested.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        ));
        for (_, popup) in self.popup_handles() {
            for control in [ID_NAME, ID_COUNT, ID_ALLOW, ID_DENY] {
                let Ok(child) = GetDlgItem(Some(popup), control) else {
                    continue;
                };
                let [x, y, width, height] = place(control);
                ignore(MoveWindow(
                    child,
                    self.px(x),
                    self.px(y),
                    self.px(width),
                    self.px(height),
                    true,
                ));
                let kind = match control {
                    ID_NAME => FontKind::Semi20,
                    ID_COUNT => FontKind::Semi13,
                    _ => FontKind::Message,
                };
                ignore(SendMessageW(
                    child,
                    WM_SETFONT,
                    Some(self.font(kind)),
                    Some(LPARAM(1)),
                ));
            }
        }
    }
}
