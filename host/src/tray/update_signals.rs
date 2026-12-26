//! The named mutexes that tell setup what this tray is doing. A mutex exists exactly while its state holds; it
//! carries no data, and it goes with the process.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

/// Held while this PC is in a session: setup stops nothing before it has been gone for a while.
pub const HOST_SESSION: &str = "Local\\BubblePlay.Tray.HostSession";
/// Held while the host is registered with the relay. Setup decides with it whether a new version stays.
pub const RELAY_ONLINE: &str = "Local\\BubblePlay.Tray.RelayOnline";

pub struct NamedMutex {
    name: &'static str,
    handle: Option<HANDLE>,
}

impl NamedMutex {
    pub fn new(name: &'static str) -> Self {
        Self { name, handle: None }
    }

    pub fn sync(&mut self, held: bool) {
        match (held, self.handle) {
            (true, None) => {
                let name: Vec<u16> = self.name.encode_utf16().chain([0]).collect();
                // SAFETY: NUL-terminated name; the handle is closed on release or drop.
                self.handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }.ok();
            }
            (false, Some(handle)) => {
                // SAFETY: the handle was created by us and is closed once.
                unsafe { CloseHandle(handle).ok() };
                self.handle = None;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
impl NamedMutex {
    pub fn is_held(&self) -> bool {
        self.handle.is_some()
    }
}

impl Drop for NamedMutex {
    fn drop(&mut self) {
        self.sync(false);
    }
}
