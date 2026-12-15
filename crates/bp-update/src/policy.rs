//! What an update may be, where it may come from, and the final check on the file that is about to run.

use std::io::Read;

use sha2::{Digest, Sha256};

use crate::manifest::{expected_file_name, Manifest};
use crate::version::Version;
use crate::Refusal;

/// The manifest is the one small file the client asks GitHub for. "latest" is never a pre-release in GitHub's
/// terms: releases of this project are published as ordinary releases, so alpha builds update each other too.
pub const MANIFEST_URL: &str =
    "https://github.com/BubbleBuffer/BubblePlay/releases/latest/download/update-manifest.json";
/// Hosts a download may be fetched from, redirects included. Exact names: no suffix match.
pub const DOWNLOAD_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];
pub const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;
const RELEASE_BASE: &str = "https://github.com/BubbleBuffer/BubblePlay/releases/download";

/// Refuse a downgrade or a repeat: only a strictly newer version is an update.
pub fn check_newer(running: &Version, manifest: &Manifest) -> Result<(), Refusal> {
    if manifest.version > *running {
        Ok(())
    } else {
        Err(Refusal::NotNewer {
            offered: manifest.version.as_str().to_string(),
            running: running.as_str().to_string(),
        })
    }
}

/// Admin mode from a per-user install re-installs the running version in the protected layout: the same version is
/// fine, an older one never is.
pub fn check_not_older(running: &Version, manifest: &Manifest) -> Result<(), Refusal> {
    if manifest.version >= *running {
        Ok(())
    } else {
        check_newer(running, manifest)
    }
}

/// The address of the installer a verified manifest names.
pub fn installer_url(manifest: &Manifest) -> String {
    format!(
        "{RELEASE_BASE}/v{}/{}",
        manifest.version.as_str(),
        expected_file_name(&manifest.version)
    )
}

/// An address the client may fetch or follow a redirect to: `https`, an allow-listed host, no credentials,
/// no explicit port, no fragment.
pub fn check_url(url: &str) -> Result<(), Refusal> {
    let bad = || Refusal::BadUrl(url.chars().take(96).collect());
    let rest = url.strip_prefix("https://").ok_or_else(bad)?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    if authority.is_empty()
        || authority.contains(['@', ':', '\\', ' ', '%'])
        || tail.contains(['#', '\\'])
    {
        return Err(bad());
    }
    if url.bytes().any(|b| b <= 0x20 || b >= 0x7f) {
        return Err(bad());
    }
    if DOWNLOAD_HOSTS
        .iter()
        .any(|host| host.eq_ignore_ascii_case(authority))
    {
        Ok(())
    } else {
        Err(bad())
    }
}

/// Check the exact bytes about to be executed against the manifest: size first, then SHA-256. Reads at most one
/// byte more than the manifest's size, so an endless or oversized stream cannot cost more than that.
pub fn verify_installer<R: Read>(mut file: R, manifest: &Manifest) -> Result<(), Refusal> {
    let mut hasher = Sha256::new();
    let mut seen = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let remaining = manifest.size + 1 - seen;
        let want = remaining.min(buffer.len() as u64) as usize;
        let n = file
            .read(&mut buffer[..want])
            .map_err(|e| Refusal::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        seen += n as u64;
        if seen > manifest.size {
            return Err(Refusal::SizeMismatch {
                expected: manifest.size,
                actual: seen,
            });
        }
        hasher.update(&buffer[..n]);
    }
    if seen != manifest.size {
        return Err(Refusal::SizeMismatch {
            expected: manifest.size,
            actual: seen,
        });
    }
    if hasher.finalize().as_slice() == manifest.sha256 {
        Ok(())
    } else {
        Err(Refusal::HashMismatch)
    }
}
