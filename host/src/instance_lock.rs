//! One serving host per data folder.
//!
//! The lock is a file opened without sharing, so it holds across Windows sessions and users of
//! the same folder, and the system drops it when the process dies, however it dies. A second host
//! (a manual start, an update that starts the new host before the old one is gone) used to run
//! next to the first and the two kicked each other off the relay every 30 seconds.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Exit code of a host that found another one serving the same data folder.
pub const BUSY_EXIT_CODE: i32 = 75;
/// How long a starting host waits for the previous one to let go.
pub const HANDOVER_WAIT: Duration = Duration::from_secs(10);

const LOCK_FILE: &str = "host.lock";
const RETRY: Duration = Duration::from_millis(200);

/// Held for the life of the process.
pub struct InstanceLock {
    _file: Option<File>,
}

/// `%LOCALAPPDATA%\BubblePlay` (or the tray's data dir override): the same folder the tray uses.
pub fn default_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("BUBBLEPLAY_TRAY_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    match std::env::var_os("LOCALAPPDATA").filter(|d| !d.is_empty()) {
        Some(base) => PathBuf::from(base).join("BubblePlay"),
        None => std::env::temp_dir().join("BubblePlay"),
    }
}

fn open_exclusive(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    options.open(path)
}

fn is_held_elsewhere(error: &io::Error) -> bool {
    // ERROR_SHARING_VIOLATION: another process has the file open without sharing.
    cfg!(windows) && matches!(error.raw_os_error(), Some(32))
}

/// Take the lock in `dir`, waiting up to `wait` for another host to let go. `None` means another
/// host still holds it. A folder that cannot be written serves without a lock (the host must
/// not stay down over a lock file).
pub fn acquire(dir: &Path, wait: Duration) -> Option<InstanceLock> {
    std::fs::create_dir_all(dir).ok();
    let path = dir.join(LOCK_FILE);
    let deadline = Instant::now() + wait;
    loop {
        match open_exclusive(&path) {
            Ok(file) => return Some(InstanceLock { _file: Some(file) }),
            Err(error) if is_held_elsewhere(&error) => {
                if Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(RETRY);
            }
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "host lock unavailable; serving without it");
                return Some(InstanceLock { _file: None });
            }
        }
    }
}

/// The serve entry: take the lock for this user's data folder, or log one line and exit with
/// [`BUSY_EXIT_CODE`] after the handover wait; then restore the headless cursor support.
pub fn enter_serve() -> InstanceLock {
    match acquire(&default_dir(), HANDOVER_WAIT) {
        Some(lock) => {
            if !crate::test_input_sink::active() {
                crate::input::recover_headless_cursor_support();
            }
            lock
        }
        None => {
            tracing::error!("another BubblePlay host is already serving this data folder; exiting");
            crate::logging::flush();
            std::process::exit(BUSY_EXIT_CODE);
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_second_host_in_the_same_folder_waits_then_gives_up_and_takes_over_after_a_release() {
        let dir = std::env::temp_dir().join(format!("bp-host-lock-{}", std::process::id()));
        let first = acquire(&dir, Duration::ZERO).expect("the first host takes the lock");
        let started = Instant::now();
        assert!(acquire(&dir, Duration::from_millis(500)).is_none());
        assert!(
            started.elapsed() >= Duration::from_millis(400),
            "it waited for the handover"
        );
        drop(first);
        assert!(
            acquire(&dir, Duration::ZERO).is_some(),
            "released lock is free"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
