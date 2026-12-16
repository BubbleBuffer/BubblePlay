//! Download side of the self-update: the signed manifest, the installer file and the checks before it runs.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

use bp_update::{
    check_newer, check_not_older, check_url, installer_url, next_hop, open_envelope,
    verify_installer, Hop, Manifest, Refusal, TrustedKey, Version, MANIFEST_URL,
    MAX_ENVELOPE_BYTES, MAX_HOPS,
};

#[cfg(feature = "update-test")]
use super::update_test;
use super::Outcome;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The installer is opened with read sharing only: nobody can write, truncate or delete it while we hold it.
const FILE_SHARE_READ: u32 = 1;

/// Removes every downloaded installer, the signed manifest and any partial file: after a refused check nothing
/// of the download stays behind to be offered again.
pub(super) fn discard(dir: &Path) {
    remove_downloads(dir, None);
    for name in ["manifest.json", "manifest.next", "response-head.txt"] {
        fs::remove_file(dir.join(name)).ok();
    }
}

/// Whether the update folder holds a downloaded installer or manifest.
pub(super) fn has_downloads(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        name == "manifest.json" || name.starts_with("BubblePlay-Setup-")
    })
}

/// Opens the installer for `manifest` with read sharing only and checks size and SHA-256 on that handle. The
/// handle stays open for the caller, so the verified bytes are the executed bytes.
pub(super) fn open_verified(dir: &Path, manifest: &Manifest) -> Result<(PathBuf, File), String> {
    let path = dir.join(&manifest.file);
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .map_err(|_| "the update installer is missing".to_owned())?;
    verify_installer(&mut file, manifest).map_err(|e| e.to_string())?;
    Ok((path, file))
}

/// Newer is an update; `same_ok` (Admin mode from a per-user install) also takes the running version.
fn check(running: &Version, manifest: &Manifest, same_ok: bool) -> Result<(), Refusal> {
    if same_ok {
        check_not_older(running, manifest)
    } else {
        check_newer(running, manifest)
    }
}

/// The downloaded update, if its manifest still verifies, is newer than `running`, and its installer matches the
/// manifest by size and hash. Anything else deletes the download: a bad file is not kept to be offered later.
pub(super) fn load_ready(
    dir: &Path,
    running: &Version,
    keys: &[TrustedKey],
    same_ok: bool,
) -> Result<(Manifest, PathBuf, File), String> {
    let result = fs::read(dir.join("manifest.json"))
        .map_err(|_| "no update has been downloaded".to_owned())
        .and_then(|bytes| open_envelope(&bytes, keys).map_err(|e| e.to_string()))
        .and_then(|manifest| {
            check(running, &manifest, same_ok).map_err(|e| e.to_string())?;
            let (path, file) = open_verified(dir, &manifest)?;
            Ok((manifest, path, file))
        });
    if result.is_err() && dir.join("manifest.json").exists() {
        discard(dir);
    }
    result
}

/// Worker thread: fetch the manifest, and when it names a newer release, download and verify its installer.
pub(super) fn check_and_download(
    dir: &Path,
    running: &Version,
    keys: &[TrustedKey],
    same_ok: bool,
) -> Result<Outcome, String> {
    fs::create_dir_all(dir).map_err(|e| format!("the update folder cannot be created: {e}"))?;
    let envelope_path = dir.join("manifest.next");
    fetch(
        &manifest_source(dir),
        &envelope_path,
        MAX_ENVELOPE_BYTES as u64,
        dir,
    )?;
    let bytes = fs::read(&envelope_path).map_err(|e| e.to_string())?;
    let manifest = match open_envelope(&bytes, keys) {
        Ok(manifest) => manifest,
        Err(refusal) => return Err(refusal.to_string()),
    };
    match check(running, &manifest, same_ok) {
        Ok(()) => {}
        Err(Refusal::NotNewer { .. }) => {
            remove_downloads(dir, None);
            return Ok(Outcome::UpToDate);
        }
        Err(other) => return Err(other.to_string()),
    }
    let target = dir.join(&manifest.file);
    if open_verified(dir, &manifest).is_err() {
        remove_downloads(dir, None);
        let part = dir.join(format!("{}.part", manifest.file));
        let fetched =
            fetch(&installer_source(dir, &manifest), &part, manifest.size, dir).and_then(|()| {
                let file = File::open(&part).map_err(|e| e.to_string())?;
                verify_installer(file, &manifest).map_err(|e| e.to_string())
            });
        if let Err(message) = fetched {
            discard(dir);
            return Err(message);
        }
        fs::rename(&part, &target).map_err(|e| e.to_string())?;
    }
    remove_downloads(dir, Some(&manifest.file));
    fs::rename(&envelope_path, dir.join("manifest.json")).map_err(|e| e.to_string())?;
    Ok(Outcome::Ready(manifest.version.as_str().to_owned()))
}

#[cfg(not(feature = "update-test"))]
const PROTOCOLS: &str = "=https";
#[cfg(feature = "update-test")]
const PROTOCOLS: &str = "=http,https";

#[cfg(not(feature = "update-test"))]
fn manifest_source(_dir: &Path) -> String {
    MANIFEST_URL.to_owned()
}

#[cfg(not(feature = "update-test"))]
fn installer_source(_dir: &Path, manifest: &Manifest) -> String {
    installer_url(manifest)
}

#[cfg(not(feature = "update-test"))]
fn allowed(url: &str) -> Result<(), Refusal> {
    check_url(url)
}

/// The update end-to-end build reads from the loopback server named in `test-source.json`.
#[cfg(feature = "update-test")]
fn manifest_source(dir: &Path) -> String {
    match update_test::load(dir) {
        Some(source) => format!("{}/update-manifest.json", source.base_url),
        None => MANIFEST_URL.to_owned(),
    }
}

#[cfg(feature = "update-test")]
fn installer_source(dir: &Path, manifest: &Manifest) -> String {
    match update_test::load(dir) {
        Some(source) => format!("{}/{}", source.base_url, manifest.file),
        None => installer_url(manifest),
    }
}

#[cfg(feature = "update-test")]
fn allowed(url: &str) -> Result<(), Refusal> {
    if update_test::is_loopback(url) {
        return Ok(());
    }
    check_url(url)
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
    let head_path = dir.join("response-head.txt");
    let mut current = url.to_owned();
    for _ in 0..=MAX_HOPS {
        allowed(&current).map_err(|e| e.to_string())?;
        let status = Command::new(system_directory()?.join("curl.exe"))
            .args([
                "-q",
                "--silent",
                "--show-error",
                "--proto",
                PROTOCOLS,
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

/// `GetSystemDirectoryW`, not the `SystemRoot` variable: nothing the user's environment says picks the program.
fn system_directory() -> Result<PathBuf, String> {
    let mut buffer = [0u16; 260];
    // SAFETY: the slice is writable memory of the stated length.
    let length = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    if length == 0 || length >= buffer.len() {
        return Err("the Windows folder cannot be found".to_owned());
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..length])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bp_update::testing::{signed_manifest, trusted_key};

    const INSTALLER: &[u8] = b"synthetic installer, never run";

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bp-fetch-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).expect("test folder");
        dir
    }

    fn download(dir: &Path, installer: &[u8]) {
        fs::write(
            dir.join("manifest.json"),
            signed_manifest("t", 7, "9.0.0", INSTALLER),
        )
        .expect("manifest");
        fs::write(dir.join("BubblePlay-Setup-9.0.0.exe"), installer).expect("installer");
    }

    #[test]
    fn an_installer_that_differs_from_the_manifest_is_deleted_not_offered() {
        let dir = folder("swap");
        // Same size, other bytes: only the hash tells them apart.
        let mut other = INSTALLER.to_vec();
        other[0] ^= 1;
        download(&dir, &other);
        let running = Version::parse("0.1.0").expect("version");
        let keys = [trusted_key("t", 7)];
        assert!(load_ready(&dir, &running, &keys, false).is_err());
        assert!(!dir.join("BubblePlay-Setup-9.0.0.exe").exists());
        assert!(!dir.join("manifest.json").exists());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_verified_installer_is_held_so_it_cannot_be_swapped() {
        let dir = folder("held");
        download(&dir, INSTALLER);
        let running = Version::parse("0.1.0").expect("version");
        let (_, path, held) =
            load_ready(&dir, &running, &[trusted_key("t", 7)], false).expect("ready");
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        assert!(fs::remove_file(&path).is_err());
        assert!(fs::rename(&path, dir.join("moved.exe")).is_err());
        drop(held);
        assert!(fs::remove_file(&path).is_ok());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn fetch_refuses_addresses_outside_github_before_any_connection() {
        let dir = folder("urls");
        let out = dir.join("out.bin");
        for url in [
            "http://github.com/BubbleBuffer/BubblePlay/releases/latest/download/update-manifest.json",
            "https://example.com/update-manifest.json",
            "https://github.com.evil.test/x",
            "https://user@github.com/x",
        ] {
            let refused = fetch(url, &out, 1024, &dir).expect_err(url);
            assert!(!refused.contains("curl") && !refused.contains("reached"), "{url}: {refused}");
            assert!(!out.exists(), "{url}");
        }
        fs::remove_dir_all(dir).ok();
    }
}
