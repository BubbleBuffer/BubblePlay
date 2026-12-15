//! While this PC is a viewer in a session, a named mutex is held so the tray's updater never starts an
//! installer in the middle of it (host/src/tray/self_update.rs checks the same name).

/// The name the tray looks for.
#[cfg_attr(not(windows), allow(dead_code))]
pub const NAME: &str = "Local\\BubblePlay.App.ViewerSession";

#[cfg(windows)]
mod imp {
    use std::sync::Mutex;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Threading::CreateMutexW;

    /// The raw mutex handle while one is held (HANDLE itself is not `Send`).
    static HELD: Mutex<Option<isize>> = Mutex::new(None);

    pub fn sync(active: bool) {
        let mut held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match (active, *held) {
            (true, None) => {
                let name: Vec<u16> = super::NAME.encode_utf16().chain(Some(0)).collect();
                // SAFETY: `name` is NUL-terminated and outlives the call.
                if let Ok(handle) = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) } {
                    *held = Some(handle.0 as isize);
                }
            }
            (false, Some(raw)) => {
                // SAFETY: `raw` is the handle CreateMutexW returned above and is closed once.
                unsafe { CloseHandle(HANDLE(raw as *mut core::ffi::c_void)) }.ok();
                *held = None;
            }
            _ => {}
        }
    }
}

/// Hold the guard while `active`, release it otherwise. Cheap when nothing changes.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn sync(active: bool) {
    #[cfg(windows)]
    imp::sync(active);
}
