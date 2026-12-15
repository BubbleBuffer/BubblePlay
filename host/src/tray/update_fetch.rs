//! Download side of the self-update: the signed manifest, the installer file and the checks before it runs.

use std::fs::{self, File};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use bp_update::{
    check_newer, check_url, installer_url, next_hop, open_envelope, verify_installer, Hop,
    Manifest, Refusal, TrustedKey, Version, MANIFEST_URL, MAX_ENVELOPE_BYTES, MAX_HOPS,
};

use super::Outcome;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The downloaded update, if its manifest still verifies, is newer than `running`, and its file is there.
pub(super) fn load_ready(
    dir: &Path,
    running: &Version,
    keys: &[TrustedKey],
) -> Result<(Manifest, PathBuf), String> {
    let bytes = fs::read(dir.join("manifest.json"))
        .map_err(|_| "no update has been downloaded".to_owned())?;
    let manifest = open_envelope(&bytes, keys).map_err(|e| e.to_string())?;
    check_newer(running, &manifest).map_err(|e| e.to_string())?;
    let path = dir.join(&manifest.file);
    let size = fs::metadata(&path)
        .map_err(|_| "the update installer is missing".to_owned())?
        .len();
    if size != manifest.size {
        return Err("the update installer has the wrong size".to_owned());
    }
    Ok((manifest, path))
}

/// Worker thread: fetch the manifest, and when it names a newer release, download and verify its installer.
pub(super) fn check_and_download(
    dir: &Path,
    running: &Version,
    keys: &[TrustedKey],
) -> Result<Outcome, String> {
    fs::create_dir_all(dir).map_err(|e| format!("the update folder cannot be created: {e}"))?;
    let envelope_path = dir.join("manifest.next");
    fetch(MANIFEST_URL, &envelope_path, MAX_ENVELOPE_BYTES as u64, dir)?;
    let bytes = fs::read(&envelope_path).map_err(|e| e.to_string())?;
    let manifest = match open_envelope(&bytes, keys) {
        Ok(manifest) => manifest,
        Err(refusal) => return Err(refusal.to_string()),
    };
    match check_newer(running, &manifest) {
        Ok(()) => {}
        Err(Refusal::NotNewer { .. }) => {
            remove_downloads(dir, None);
            return Ok(Outcome::UpToDate);
        }
        Err(other) => return Err(other.to_string()),
    }
    let target = dir.join(&manifest.file);
    let ready = fs::metadata(&target)
        .map(|m| m.len() == manifest.size)
        .unwrap_or(false);
    if !ready {
        remove_downloads(dir, None);
        let part = dir.join(format!("{}.part", manifest.file));
        fetch(&installer_url(&manifest), &part, manifest.size, dir)?;
        let file = File::open(&part).map_err(|e| e.to_string())?;
        verify_installer(file, &manifest).map_err(|e| e.to_string())?;
        fs::rename(&part, &target).map_err(|e| e.to_string())?;
    }
    remove_downloads(dir, Some(&manifest.file));
    fs::rename(&envelope_path, dir.join("manifest.json")).map_err(|e| e.to_string())?;
    Ok(Outcome::Ready(manifest.version.as_str().to_owned()))
}

/// Deletes downloaded installers (and partial files) other than `keep`.
fn remove_downloads(dir: &Path, keep: Option<&str>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("BubblePlay-Setup-") && Some(name.as_str()) != keep {
            fs::remove_file(entry.path()).ok();
        }
    }
}

/// Download `url` to `out`, one hop at a time: every address, redirects included, is checked before curl
/// connects to it. curl.exe ships with Windows; the manifest signature and the installer hash decide trust, not
/// the transport.
fn fetch(url: &str, out: &Path, cap: u64, dir: &Path) -> Result<(), String> {
    let curl = Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32")
        .join("curl.exe");
    let head_path = dir.join("response-head.txt");
    let mut current = url.to_owned();
    for _ in 0..=MAX_HOPS {
        check_url(&current).map_err(|e| e.to_string())?;
        let status = Command::new(&curl)
            .args([
                "-q",
                "--silent",
                "--show-error",
                "--proto",
                "=https",
                "--max-redirs",
                "0",
            ])
            .args([
                "--connect-timeout",
                "20",
                "--max-time",
                "900",
                "--user-agent",
                "BubblePlay-update",
            ])
            .arg("--max-filesize")
            .arg(cap.to_string())
            .arg("--dump-header")
            .arg(&head_path)
            .arg("--output")
            .arg(out)
            .args(["--", &current])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("curl could not be started: {e}"))?;
        if !status.success() {
            return Err("the update server could not be reached".to_owned());
        }
        let head = fs::read_to_string(&head_path).unwrap_or_default();
        match next_hop(&current, &head).map_err(|e| e.to_string())? {
            Hop::Done => {
                let size = fs::metadata(out).map(|m| m.len()).unwrap_or(0);
                return if size <= cap {
                    Ok(())
                } else {
                    Err(Refusal::BadSize(size).to_string())
                };
            }
            Hop::Redirect(next) => current = next,
        }
    }
    Err(Refusal::TooManyRedirects.to_string())
}
