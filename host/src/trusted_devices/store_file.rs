//! File plumbing for the trusted-device list: temporary names, write-through renames and the
//! atomic save with its short-lived `.bak`.
use anyhow::{anyhow, Context, Result};
use rand_core::{OsRng, RngCore};
use std::fs;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A new, unused name beside `path` for a temporary copy.
fn unique_temp_beside(path: &Path) -> Result<PathBuf> {
    let mut random = [0u8; 8];
    OsRng
        .try_fill_bytes(&mut random)
        .map_err(|_| anyhow!("creating a temporary name for the trusted device list failed"))?;
    Ok(path.with_file_name(format!(
        "{}.{}.{:016x}.tmp",
        file_name(path),
        std::process::id(),
        u64::from_le_bytes(random)
    )))
}

/// Removes a temporary file when dropped. After a successful rename there is nothing to remove,
/// and the error is ignored.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_file(&self.0).ok();
    }
}

/// Writes `bytes` to `path` through a temporary file. The previous file is copied to `.bak` first,
/// so a failed backup stops the save with the list still in place; the `.bak` is removed once the
/// new file has been read back. Renames use `MoveFileExW` with write-through, as the tray's key file does.
pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).context("creating the trusted device folder")?;
    }
    let temp = Scratch(unique_temp_beside(path)?);
    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp.0)
            .context("creating the temporary trusted device file")?;
        file.write_all(bytes)
            .context("writing the temporary trusted device file")?;
        file.sync_all()
            .context("syncing the temporary trusted device file")?;
    }
    let backup = path.with_file_name(format!("{}.bak", file_name(path)));
    if path.exists() {
        let backup_temp = Scratch(unique_temp_beside(path)?);
        fs::copy(path, &backup_temp.0).context("copying the trusted device list to its backup")?;
        replace_file(&backup_temp.0, &backup)?;
    }
    replace_file(&temp.0, path)?;
    // Once the new list reads back intact, the old one is removed: a leftover `.bak` could hold a
    // revoked device, and nothing ever loads it automatically.
    anyhow::ensure!(
        fs::read(path).context("reading back the trusted device list")? == bytes,
        "the saved trusted device list differs from what was written; the previous list is kept as {}",
        backup.display()
    );
    if backup.exists() {
        fs::remove_file(&backup).context("removing the previous trusted device list")?;
    }
    Ok(())
}

/// Renames `source` over `target`, replacing it, and waits until the rename is on disk.
fn replace_file(source: &Path, target: &Path) -> Result<()> {
    let source = wide(source);
    let target = wide(target);
    // SAFETY: both null-terminated buffers outlive this synchronous call.
    let result = unsafe {
        MoveFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(target.as_ptr()),
            MOVEFILE_WRITE_THROUGH | MOVEFILE_REPLACE_EXISTING,
        )
    };
    result.context("replacing the trusted device list")
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}
