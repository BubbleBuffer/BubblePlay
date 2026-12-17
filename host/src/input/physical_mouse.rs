//! The MouseKeys setting behind the headless cursor, and whether a real mouse is attached.
//!
//! Windows reports no mouse and hides the cursor when MouseKeys is switched off after being
//! switched on with no mouse present, even when a real mouse was attached in between (a KVM
//! switch, a replugged receiver). So the setting is released only while no mouse is attached.

use std::time::{Duration, Instant};

use windows::Win32::UI::Accessibility::MOUSEKEYS;
use windows::Win32::UI::Input::{GetRawInputDeviceList, RAWINPUTDEVICELIST, RIM_TYPEMOUSE};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETMOUSEKEYS, SPI_SETMOUSEKEYS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

/// How long one look at the attached devices counts while the setting is held.
const RECHECK: Duration = Duration::from_secs(1);

/// Whether the release of an owned setting has to wait for the real mouse to go.
#[derive(Default)]
pub(super) struct ReleaseHold {
    /// When to look at the devices again; set while the release is held back.
    next_check: Option<Instant>,
}

impl ReleaseHold {
    /// Whether to keep the setting on now. `attached` is asked at most once per [`RECHECK`].
    pub fn holds(
        &mut self,
        active: bool,
        owned: bool,
        now: Instant,
        attached: impl FnOnce() -> bool,
    ) -> bool {
        if active || !owned {
            self.next_check = None;
            return false;
        }
        if self.next_check.is_some_and(|at| now < at) {
            return true;
        }
        let held = attached();
        if held && self.next_check.is_none() {
            tracing::info!("headless cursor support kept on: a mouse is attached");
        }
        self.next_check = held.then(|| now + RECHECK);
        held
    }
}

/// A mouse is attached, by the raw input device list: `SM_MOUSEPRESENT` also counts MouseKeys.
pub(super) fn mouse_attached() -> bool {
    let size = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0;
    // SAFETY: without a buffer the call only reports the number of devices.
    if unsafe { GetRawInputDeviceList(None, &raw mut count, size) } == u32::MAX || count == 0 {
        return false;
    }
    // Room for devices that arrive between the two calls.
    count += 8;
    let mut devices = vec![RAWINPUTDEVICELIST::default(); count as usize];
    // SAFETY: the buffer holds `count` entries of the size passed.
    let read = unsafe { GetRawInputDeviceList(Some(devices.as_mut_ptr()), &raw mut count, size) };
    read != u32::MAX
        && devices
            .iter()
            .take(read as usize)
            .any(|device| device.dwType == RIM_TYPEMOUSE)
}

pub(super) fn read_mouse_keys() -> windows::core::Result<MOUSEKEYS> {
    let mut settings = MOUSEKEYS {
        cbSize: std::mem::size_of::<MOUSEKEYS>() as u32,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETMOUSEKEYS,
            settings.cbSize,
            Some((&raw mut settings).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
    }
    Ok(settings)
}

pub(super) fn write_mouse_keys(settings: &MOUSEKEYS) -> windows::core::Result<()> {
    let mut settings = *settings;
    unsafe {
        SystemParametersInfoW(
            SPI_SETMOUSEKEYS,
            settings.cbSize,
            Some((&raw mut settings).cast()),
            // No SPIF_UPDATEINIFILE: the change is limited to this login session.
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reported case: a mouse is attached during a session that began without one.
    #[test]
    fn the_setting_is_released_only_once_no_mouse_is_attached() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut hold = ReleaseHold::default();
        assert!(!hold.holds(true, true, at(0), || true), "viewer connected");
        assert!(hold.holds(false, true, at(10), || true), "viewer left");
        assert!(
            hold.holds(false, true, at(500), || panic!("asked again too soon")),
            "still held between looks"
        );
        assert!(hold.holds(false, true, at(1100), || true), "still attached");
        assert!(!hold.holds(true, true, at(1200), || true), "viewer is back");
        assert!(hold.holds(false, true, at(1300), || true), "left again");
        assert!(!hold.holds(false, true, at(2400), || false), "mouse gone");
        assert!(
            !hold.holds(false, false, at(2500), || true),
            "nothing to release"
        );
    }
}
