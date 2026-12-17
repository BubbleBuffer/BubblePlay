//! The Windows clipboard: owner window, CF_UNICODETEXT and the registered PNG format.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowThreadProcessId, HWND_MESSAGE,
    WINDOW_EX_STYLE, WS_POPUP,
};

use super::Content;

/// A failure here leaves nothing to undo.
fn ignore<T, E>(_result: Result<T, E>) {}

/// Whether the window in front belongs to this process.
pub(super) fn app_in_front() -> bool {
    // SAFETY: both calls only read process state.
    unsafe {
        let front = GetForegroundWindow();
        if front.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(front, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

/// This computer's clipboard sequence number: it changes with every copy.
pub(super) fn sequence() -> u32 {
    // SAFETY: only asks.
    unsafe { GetClipboardSequenceNumber() }
}

/// Replaces the clipboard with `content`: CF_UNICODETEXT, or the registered "PNG" format.
pub(super) fn write(content: &Content) -> Result<(), ()> {
    // SAFETY: the owner window is created and destroyed here, and every handle given to the
    // clipboard is moved memory that is not touched afterwards.
    unsafe {
        // An owner is needed: EmptyClipboard on a clipboard opened with no owner makes
        // SetClipboardData fail.
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
        .map_err(|_| ())?;
        let result = open(owner).and_then(|()| {
            let result = fill(content);
            ignore(CloseClipboard());
            result
        });
        ignore(DestroyWindow(owner));
        result
    }
}

/// Another program may hold the clipboard for a moment.
unsafe fn open(owner: HWND) -> Result<(), ()> {
    for _ in 0..10 {
        if OpenClipboard(Some(owner)).is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Err(())
}

unsafe fn fill(content: &Content) -> Result<(), ()> {
    EmptyClipboard().map_err(|_| ())?;
    match content {
        Content::Text(text) => {
            let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            let bytes = wide
                .iter()
                .flat_map(|unit| unit.to_le_bytes())
                .collect::<Vec<u8>>();
            put(CF_UNICODETEXT.0 as u32, &bytes)
        }
        Content::Png(data) => {
            let format = RegisterClipboardFormatW(w!("PNG"));
            if format == 0 {
                return Err(());
            }
            put(format, data)
        }
    }
}

unsafe fn put(format: u32, bytes: &[u8]) -> Result<(), ()> {
    let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|_| ())?;
    let target = GlobalLock(memory).cast::<u8>();
    if target.is_null() {
        ignore(GlobalFree(Some(memory)));
        return Err(());
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
    ignore(GlobalUnlock(memory));
    // On success the system owns the memory.
    if SetClipboardData(format, Some(HANDLE(memory.0))).is_err() {
        ignore(GlobalFree(Some(memory)));
        return Err(());
    }
    Ok(())
}
