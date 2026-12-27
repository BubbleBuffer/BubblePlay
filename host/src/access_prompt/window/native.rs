//! Small Win32 pieces the popup is built from: BubblePlay's colours, the font roles, wide strings
//! and window classes.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    GetLastError, COLORREF, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{DEFAULT_CHARSET, LOGFONTW};
use windows::Win32::UI::HiDpi::SystemParametersInfoForDpi;
use windows::Win32::UI::WindowsAndMessaging::{
    LoadCursorW, RegisterClassW, IDC_ARROW, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, WNDCLASSW,
};

/// Font roles. The popup thread builds one font per role and DPI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum FontKind {
    Message,
    Semi20,
    Semi13,
}

pub(super) const RGB_MILK: (u8, u8, u8) = (0xF3, 0xEF, 0xE7);
pub(super) const RGB_RAISED: (u8, u8, u8) = (0xFF, 0xFA, 0xF1);
pub(super) const RGB_CLOTH: (u8, u8, u8) = (0xDC, 0xD4, 0xC8);
pub(super) const RGB_INK: (u8, u8, u8) = (0x28, 0x2A, 0x2F);
pub(super) const RGB_TAUPE: (u8, u8, u8) = (0x62, 0x5C, 0x55);
pub(super) const RGB_SOFT: (u8, u8, u8) = (0xB8, 0xAD, 0xA1);
pub(super) const RGB_DUVET: (u8, u8, u8) = (0x2F, 0x31, 0x38);
pub(super) const RGB_CREAM: (u8, u8, u8) = (0xC6, 0xBA, 0xAC);
pub(super) const RGB_APRICOT: (u8, u8, u8) = (0xF0, 0xA0, 0x64);

pub(super) fn colorref((r, g, b): (u8, u8, u8)) -> COLORREF {
    COLORREF(u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16))
}

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub(super) fn register_class(
    name: PCWSTR,
    proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    instance: HINSTANCE,
) -> bool {
    // SAFETY: the class data is plain values that RegisterClassW copies. A class that is already
    // registered by an earlier window counts as success.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&class) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS
    }
}

/// The system message font's LOGFONT (Segoe UI 9 pt) for `dpi`, or a plain fallback.
pub(super) unsafe fn message_font_logfont(dpi: u32) -> LOGFONTW {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    let read = SystemParametersInfoForDpi(
        SPI_GETNONCLIENTMETRICS.0,
        metrics.cbSize,
        Some(std::ptr::addr_of_mut!(metrics).cast::<std::ffi::c_void>()),
        0,
        dpi,
    );
    if read.is_ok() {
        return metrics.lfMessageFont;
    }
    let mut log = LOGFONTW {
        lfHeight: -(12 * dpi as i32 / 96),
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    for (slot, unit) in log.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
        *slot = unit;
    }
    log
}
