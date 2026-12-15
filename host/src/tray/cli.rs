//! Actions of `bubbleplay_tray.exe` that do not start the tray: `--quit` and `--send-files`.

use std::path::PathBuf;

use anyhow::Result;

use crate::platform::{self, data_dir, named_mutex_exists, TRAY_MUTEX, TRAY_QUIT_EVENT};

/// Where `--send-files` spools requests for the host (`file_service`).
pub fn sendto_dir() -> PathBuf {
    data_dir().join("sendto")
}

/// Explorer "Send to > BubblePlay": write a spool request the running host
/// turns into a file offer. Nothing is sent until the client downloads.
pub fn send_files(paths: Vec<PathBuf>) -> Result<i32> {
    let paths: Vec<PathBuf> = paths
        .into_iter()
        .filter(|path| !path.as_os_str().is_empty())
        .map(|path| std::path::absolute(&path).unwrap_or(path))
        .collect();
    if paths.is_empty() {
        return Ok(2);
    }
    bubbleplay_host::file_service::write_spool_request(&sendto_dir(), &paths)?;
    Ok(0)
}

pub fn quit_running_tray() -> Result<i32> {
    // This command only requests shutdown. Avoid desktop window discovery and
    // never wait for the other process's message loop or child cleanup.
    if named_mutex_exists(&crate::scoped(TRAY_MUTEX)) {
        platform::signal_existing_event(&crate::scoped(TRAY_QUIT_EVENT))?;
    }
    Ok(0)
}
