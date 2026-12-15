use super::*;

impl Ui {
    /// Light or dark apps, and high contrast, as the system has them now.
    pub(super) unsafe fn detect_theme(&self) {
        let mut info = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let read = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some(std::ptr::addr_of_mut!(info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        self.high_contrast
            .set(read.is_ok() && info.dwFlags.0 & HCF_HIGHCONTRASTON.0 != 0);
        let path = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let name = wide("AppsUseLightTheme");
        let mut key = HKEY::default();
        let mut value = [0u8; 4];
        let mut bytes = value.len() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let opened = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            None,
            KEY_READ,
            &mut key,
        )
        .ok()
        .is_ok();
        let mut light = true;
        if opened {
            if RegQueryValueExW(
                key,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(value.as_mut_ptr()),
                Some(&mut bytes),
            )
            .ok()
            .is_ok()
            {
                light = u32::from_le_bytes(value) != 0;
            }
            ignore(RegCloseKey(key));
        }
        self.system_dark.set(!light);
    }

    pub(super) fn colours(&self) -> ((u8, u8, u8), (u8, u8, u8)) {
        if self.dark() {
            (RGB_DUVET, RGB_MILK)
        } else {
            (RGB_MILK, RGB_INK)
        }
    }

    pub(super) fn brush(&self, rgb: (u8, u8, u8)) -> HBRUSH {
        if self.high_contrast.get() {
            // SAFETY: system brushes are shared and never freed by the caller.
            return unsafe { GetSysColorBrush(COLOR_WINDOW) };
        }
        *self
            .brushes
            .borrow_mut()
            .entry(rgb)
            // SAFETY: CreateSolidBrush has no preconditions; freed in `release_resources`.
            .or_insert_with(|| unsafe { CreateSolidBrush(colorref(rgb)) })
    }

    pub(super) fn text_colour(&self) -> COLORREF {
        if self.high_contrast.get() {
            // SAFETY: GetSysColor has no preconditions.
            return COLORREF(unsafe { GetSysColor(COLOR_WINDOWTEXT) });
        }
        colorref(self.colours().1)
    }

    pub(super) unsafe fn make_fonts(&self) {
        let mut fonts = self.fonts.borrow_mut();
        for font in fonts.values() {
            ignore(DeleteObject((*font).into()));
        }
        fonts.clear();
        let message = message_font_logfont(self.dpi.get());
        for (kind, px) in [
            (FontKind::Message, 0),
            (FontKind::Semi20, 20),
            (FontKind::Semi13, 13),
        ] {
            let mut log = message;
            if px != 0 {
                log.lfHeight = -self.px(px);
                log.lfWeight = 600;
                log.lfFaceName = [0; 32];
                for (slot, unit) in log
                    .lfFaceName
                    .iter_mut()
                    .zip("Segoe UI Semibold".encode_utf16().take(31))
                {
                    *slot = unit;
                }
            }
            log.lfQuality = CLEARTYPE_QUALITY;
            fonts.insert(kind, CreateFontIndirectW(&log));
        }
    }

    pub(super) unsafe fn release_resources(&self) {
        for (_, font) in self.fonts.borrow_mut().drain() {
            ignore(DeleteObject(font.into()));
        }
        for (_, brush) in self.brushes.borrow_mut().drain() {
            ignore(DeleteObject(brush.into()));
        }
    }

    /// Dark title bar and dark buttons when the apps theme is dark.
    pub(super) unsafe fn apply_theme(&self, hwnd: HWND) {
        let dark = i32::from(self.dark());
        ignore(DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::addr_of!(dark).cast(),
            std::mem::size_of::<i32>() as u32,
        ));
        for id in [ID_ALLOW, ID_DENY] {
            if let Ok(button) = GetDlgItem(Some(hwnd), id) {
                let theme = if self.dark() {
                    w!("DarkMode_Explorer")
                } else {
                    w!("Explorer")
                };
                ignore(SetWindowTheme(button, theme, PCWSTR::null()));
            }
        }
        ignore(InvalidateRect(Some(hwnd), None, true));
    }
}
