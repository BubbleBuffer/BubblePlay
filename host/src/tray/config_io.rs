//! Durable tray config I/O: write-through file replacement and the relay-token
//! migration from legacy DPAPI data.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rand_core::{OsRng, RngCore};
#[cfg(windows)]
use windows::core::PCWSTR;
#[cfg(windows)]
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

use super::{decode_hex, StoredHostConfig};

impl StoredHostConfig {
    /// Loads the relay credential and migrates a valid legacy DPAPI token atomically. Unknown
    /// configuration fields are kept; the old file stays as `.bak` and the replacement is read
    /// and decrypted before success. A failed decrypt or migration prevents the host start.
    pub fn load_with_token(path: &Path) -> Result<(Self, String)> {
        Self::load_with_token_codec(
            path,
            bubbleplay_host::dpapi::dpapi_protect_bytes,
            bubbleplay_host::dpapi::dpapi_unprotect_bytes_with_migration,
        )
    }

    fn load_with_token_codec(
        path: &Path,
        protect: impl Fn(&[u8]) -> Result<Vec<u8>>,
        unprotect: impl Fn(&[u8]) -> Result<(Vec<u8>, bool)>,
    ) -> Result<(Self, String)> {
        let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let mut config: Self = serde_json::from_slice(&bytes)
            .with_context(|| format!("parsing {}", path.display()))?;
        config.validate()?;
        let encrypted = zeroize::Zeroizing::new(decode_hex(&config.token_dpapi_hex)?);
        let (plain, legacy) = unprotect(&encrypted)?;
        let token = String::from_utf8(plain).context("stored token is not UTF-8")?;
        if legacy {
            let protected = protect(token.as_bytes())
                .context("protecting legacy relay credential with application entropy")?;
            config.token_dpapi_hex = protected.iter().map(|byte| format!("{byte:02X}")).collect();
            let mut document: serde_json::Value = serde_json::from_slice(&bytes)?;
            document["tokenDpapiHex"] = serde_json::Value::String(config.token_dpapi_hex.clone());
            let migrated = serde_json::to_vec_pretty(&document)?;
            let mut backup_name = path
                .file_name()
                .context("host config has no file name")?
                .to_os_string();
            backup_name.push(".bak");
            let backup = path.with_file_name(backup_name);
            write_atomic(&backup, &bytes).context("backing up legacy relay credential")?;
            write_atomic(path, &migrated).context("migrating legacy relay credential")?;
            let verified = (|| -> Result<()> {
                let saved = fs::read(path).context("reading migrated relay credential")?;
                anyhow::ensure!(
                    saved == migrated,
                    "migrated host config differs from written data"
                );
                let saved: Self =
                    serde_json::from_slice(&saved).context("parsing migrated host config")?;
                saved.validate()?;
                let encrypted = zeroize::Zeroizing::new(decode_hex(&saved.token_dpapi_hex)?);
                let (plain, legacy) = unprotect(&encrypted)?;
                let plain = zeroize::Zeroizing::new(plain);
                anyhow::ensure!(
                    !legacy && plain.as_slice() == token.as_bytes(),
                    "migrated relay credential did not round-trip with application entropy"
                );
                Ok(())
            })();
            if let Err(error) = verified {
                write_atomic(path, &bytes).context(
                    "restoring original host config after migration verification failed",
                )?;
                return Err(error)
                    .context("verifying migrated relay credential; original restored");
            }
            // Verified: the old (DPAPI-sealed) copy has no further use, so it does not linger.
            fs::remove_file(&backup).context("removing the legacy relay credential backup")?;
        }
        Ok((config, token))
    }
}

struct PendingWrite(PathBuf);

impl Drop for PendingWrite {
    fn drop(&mut self) {
        fs::remove_file(&self.0).ok();
    }
}

/// Flush a uniquely owned temporary file, close it, and replace the destination with a
/// write-through rename in the same directory. A failed operation removes only our own temp.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let mut random = [0; 8];
    OsRng
        .try_fill_bytes(&mut random)
        .map_err(|_| anyhow::anyhow!("creating tray config temporary name failed"))?;
    let temporary = path.with_file_name(format!(
        "{}.{}.{:016x}.tmp",
        path.file_name()
            .context("tray config has no file name")?
            .to_string_lossy(),
        std::process::id(),
        u64::from_le_bytes(random)
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .context("creating tray config temporary file")?;
    let owned = PendingWrite(temporary);
    let written = (|| -> Result<()> {
        file.write_all(bytes)
            .context("writing tray config temporary file")?;
        file.sync_all()
            .context("syncing tray config temporary file")
    })();
    drop(file);
    written?;
    replace_config_file(&owned.0, path)
}

#[cfg(windows)]
fn replace_config_file(source: &Path, target: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;

    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: both null-terminated buffers remain live through this synchronous call.
    unsafe {
        MoveFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(destination.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .with_context(|| format!("replacing {}", target.display()))
}

#[cfg(not(windows))]
fn replace_config_file(source: &Path, target: &Path) -> Result<()> {
    fs::rename(source, target).with_context(|| format!("replacing {}", target.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bubbleplay-tray-config-io-{name}-{}",
            std::process::id()
        ));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn legacy_relay_token_migrates_once_and_keeps_other_config_fields() {
        let dir = temp_dir("legacy-relay-token");
        let path = dir.join("host.json");
        let backup = dir.join("host.json.bak");
        let legacy = serde_json::json!({
            "worker": "wss://w.example/host-ws",
            "tokenDpapiHex": "6F6C64", // Synthetic legacy ciphertext: "old".
            "monitor": "primary",
            "futureSetting": {"keep": true},
        });
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let unprotect = |bytes: &[u8]| match bytes {
            b"old" => Ok((b"relay token".to_vec(), true)),
            b"new" => Ok((b"relay token".to_vec(), false)),
            _ => anyhow::bail!("injected unprotect failure"),
        };
        // A failed migration is a failed load, preserving the original file.
        let before = fs::read(&path).unwrap();
        assert!(StoredHostConfig::load_with_token_codec(
            &path,
            |_| anyhow::bail!("injected protect failure"),
            unprotect,
        )
        .is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(!backup.exists());

        // A protector returning unreadable ciphertext must fail the on-disk verification,
        // restore the original, and retain the flushed backup for recovery.
        assert!(StoredHostConfig::load_with_token_codec(
            &path,
            |_| Ok(b"unreadable".to_vec()),
            unprotect,
        )
        .is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read(&backup).unwrap(), before);

        let (stored, token) = StoredHostConfig::load_with_token_codec(
            &path,
            |plain| {
                assert_eq!(plain, b"relay token");
                Ok(b"new".to_vec())
            },
            unprotect,
        )
        .unwrap();
        assert_eq!(stored.token_dpapi_hex, "6E6577");
        assert_eq!(stored.monitor.as_deref(), Some("primary"));
        assert_eq!(token, "relay token");
        assert!(!backup.exists(), "a verified migration removes the backup");
        let migrated = fs::read(&path).unwrap();
        let mut expected = legacy;
        expected["tokenDpapiHex"] = "6E6577".into();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&migrated).unwrap(),
            expected
        );

        let (reloaded, reloaded_token) = StoredHostConfig::load_with_token_codec(
            &path,
            |_| anyhow::bail!("must not rewrite migrated token"),
            unprotect,
        )
        .unwrap();
        assert_eq!(reloaded, stored);
        assert_eq!(reloaded_token, token);
        assert_eq!(fs::read(&path).unwrap(), migrated);
        assert!(fs::read_dir(&dir).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp")));
        fs::remove_dir_all(dir).unwrap();
    }
}
