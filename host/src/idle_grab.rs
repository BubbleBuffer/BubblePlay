//! Copies the desktop into system memory for an idle snapshot, on a thread of its own.
//!
//! A GDI copy of the screen can block inside Windows for many seconds, for example while the
//! display changes state. The session thread therefore never makes that call itself: it waits
//! for the copy for a bounded time, and the copy uses neither the D3D11 device nor its gate, so
//! encoding, input and the socket carry on. See `docs/architecture/performance.md`.

use anyhow::{bail, Context, Result};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDCW, CreateDIBSection, DeleteDC, DeleteObject, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HDC, SRCCOPY,
};

/// A copy takes about 20 ms; past this the session goes on without the picture.
const GRAB_TIMEOUT: Duration = Duration::from_millis(500);

/// One for the whole process: a blocked copy outlives the capture that asked for it, and a
/// recreated capture must not start a second one beside it.
static GRABBER: Grabber = Grabber::new();

/// The copy did not finish in time, or an earlier one is still blocked. It says nothing about
/// the health of the Desktop Duplication session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GrabStalled {
    TimedOut,
    StillBlocked,
}

impl fmt::Display for GrabStalled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TimedOut => "desktop copy did not finish in time",
            Self::StillBlocked => "an earlier desktop copy is still blocked",
        })
    }
}

impl std::error::Error for GrabStalled {}

/// Copies the monitor `device_name` (`\\.\DISPLAYn`) as tightly packed, top-down BGRA rows.
/// The error is a [`GrabStalled`] when the copy is slow rather than refused.
pub(crate) fn grab_desktop(device_name: &str, width: u32, height: u32) -> Result<Vec<u8>> {
    let device_name = device_name.to_owned();
    GRABBER.run(GRAB_TIMEOUT, move || {
        copy_to_memory(&device_name, width, height)
    })
}

struct Grabber {
    busy: AtomicBool,
}

/// Marks the grabber free when the copy ends, also by a panic.
struct Busy(&'static AtomicBool);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Grabber {
    const fn new() -> Self {
        Self {
            busy: AtomicBool::new(false),
        }
    }

    /// Runs `copy` on a new thread and waits for it for at most `timeout`. At most one copy runs
    /// at a time. A result that comes too late is dropped, never handed to a later call: by then
    /// the picture is old, and the input desktop may have changed.
    fn run(
        &'static self,
        timeout: Duration,
        copy: impl FnOnce() -> Result<Vec<u8>> + Send + 'static,
    ) -> Result<Vec<u8>> {
        if self.busy.swap(true, Ordering::Acquire) {
            bail!(GrabStalled::StillBlocked);
        }
        let busy = Busy(&self.busy);
        let (reply, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("idle-grab".into())
            .spawn(move || {
                let copied = copy();
                // Free before the reply: the caller may ask again as soon as it has the picture.
                drop(busy);
                // Fails only when the caller stopped waiting: the late picture is dropped.
                reply.send(copied).ok();
            })
            .context("start the desktop copy thread")?;
        match result.recv_timeout(timeout) {
            Ok(copied) => copied,
            Err(RecvTimeoutError::Timeout) => bail!(GrabStalled::TimedOut),
            Err(RecvTimeoutError::Disconnected) => bail!("the desktop copy thread panicked"),
        }
    }
}

struct Dc(HDC);

impl Drop for Dc {
    fn drop(&mut self) {
        // SAFETY: the DC was created by this module and is deleted once.
        if !unsafe { DeleteDC(self.0) }.as_bool() {
            tracing::debug!("a desktop copy DC could not be deleted");
        }
    }
}

fn copy_to_memory(device_name: &str, width: u32, height: u32) -> Result<Vec<u8>> {
    let size = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .context("desktop size overflow")?;
    let name: Vec<u16> = device_name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: NUL-terminated device name; the DC is owned by `Dc`.
    let source =
        Dc(unsafe { CreateDCW(w!("DISPLAY"), PCWSTR(name.as_ptr()), PCWSTR::null(), None) });
    if source.0.is_invalid() {
        bail!("CreateDCW failed for {device_name}");
    }
    // SAFETY: `source` is a live DC; the new DC is owned by `Dc`.
    let memory = Dc(unsafe { CreateCompatibleDC(Some(source.0)) });
    if memory.0.is_invalid() {
        bail!("CreateCompatibleDC failed for {device_name}");
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut::<core::ffi::c_void>();
    // SAFETY: `info` describes a top-down 32-bit DIB; `bits` receives its storage.
    let bitmap = unsafe {
        CreateDIBSection(
            Some(memory.0),
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            None::<HANDLE>,
            0,
        )
    }
    .context("CreateDIBSection(desktop copy)")?;
    // SAFETY: both handles are live. The DIB holds `size` bytes until it is deleted below, after
    // the memory DC let go of it.
    unsafe {
        let previous = SelectObject(memory.0, bitmap.into());
        let copied = BitBlt(
            memory.0,
            0,
            0,
            width as i32,
            height as i32,
            Some(source.0),
            0,
            0,
            SRCCOPY | CAPTUREBLT,
        )
        .context("BitBlt desktop into memory")
        .and_then(|()| {
            anyhow::ensure!(
                !bits.is_null(),
                "CreateDIBSection returned no pixel storage"
            );
            Ok(std::slice::from_raw_parts(bits as *const u8, size).to_vec())
        });
        SelectObject(memory.0, previous);
        if !DeleteObject(bitmap.into()).as_bool() {
            tracing::debug!("a desktop copy bitmap could not be deleted");
        }
        copied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn stalled(result: Result<Vec<u8>>) -> Option<GrabStalled> {
        result.expect_err("no picture").downcast_ref().copied()
    }

    /// The 2026-12 host freeze: a desktop copy that Windows held for 16 seconds held the session
    /// thread and the device gate with it.
    #[test]
    fn a_blocked_copy_returns_in_time_and_its_late_picture_is_dropped() {
        static GRABBER: Grabber = Grabber::new();
        let (unblock, blocked) = mpsc::channel::<()>();
        let started = Instant::now();
        let first = GRABBER.run(Duration::from_millis(50), move || {
            blocked.recv().ok();
            Ok(vec![1])
        });
        assert_eq!(stalled(first), Some(GrabStalled::TimedOut));
        // While it is blocked, a further call neither waits nor starts a second copy.
        let second = GRABBER.run(Duration::from_secs(60), || panic!("a second copy started"));
        assert_eq!(stalled(second), Some(GrabStalled::StillBlocked));
        assert!(started.elapsed() < Duration::from_secs(10));

        unblock.send(()).expect("the copy is still waiting");
        let deadline = Instant::now() + Duration::from_secs(10);
        while GRABBER.busy.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline, "the grabber stays busy");
            std::thread::sleep(Duration::from_millis(5));
        }
        let third = GRABBER.run(Duration::from_secs(10), || Ok(vec![2]));
        assert_eq!(third.expect("a fresh picture"), vec![2]);
    }
}
