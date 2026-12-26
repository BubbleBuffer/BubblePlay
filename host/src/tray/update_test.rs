//! Compiled only with the `update-test` feature, which the update end-to-end job builds on a throwaway CI runner
//! and nothing else does. It lets that job run a whole update against a local server: the tray trusts one extra
//! key and one loopback address, both named in `test-source.json` in the update folder, and takes its commands
//! from any local process of the same user. A release build has none of this; `tools/check-release-binaries.ps1`
//! finds `MARKER` in a build that does, and both package.yml and release.yml run it.

use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use bp_update::{TrustedKey, Version};
use serde::Deserialize;

/// Present in the binary exactly when this feature is on.
pub const MARKER: &str = "BUBBLEPLAY_UPDATE_TEST_BUILD";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceFile {
    key_id: String,
    public_key: String,
    base_url: String,
}

/// The test key and the loopback address the manifest and installer come from.
pub struct Source {
    pub key: TrustedKey,
    pub base_url: String,
}

/// `<update folder>\test-source.json`, if it names a decodable key and a loopback address.
pub fn load(dir: &Path) -> Option<Source> {
    let text = std::fs::read_to_string(dir.join("test-source.json")).ok()?;
    let file: SourceFile = serde_json::from_str(&text).ok()?;
    let public: [u8; 32] = STANDARD.decode(file.public_key).ok()?.try_into().ok()?;
    let id: &'static str = Box::leak(file.key_id.into_boxed_str());
    let bare =
        is_loopback(&file.base_url) && !file.base_url["http://127.0.0.1:".len()..].contains('/');
    bare.then_some(Source {
        key: TrustedKey { id, public },
        base_url: file.base_url,
    })
}

/// Whether this package's tray counts as registered with the relay, which the runner does not have:
/// `<update folder>\test-online.json` lists the versions that do. Stands in for the host's own registration line.
pub fn counts_as_online(dir: &Path) -> bool {
    let text = std::fs::read_to_string(dir.join("test-online.json")).unwrap_or_default();
    let versions: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
    installed_version().is_some_and(|own| versions.iter().any(|v| v == own.as_str()))
}

/// `http://127.0.0.1:<port>/...`: the only plain-HTTP address this build will fetch from.
pub fn is_loopback(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://127.0.0.1:") else {
        return false;
    };
    let (port, _) = rest.split_once('/').unwrap_or((rest, ""));
    !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit())
}

/// The version of the installed package, from the `release-manifest.json` next to the tray. These test packages
/// share one set of binaries, so the version baked in at build time cannot tell them apart.
pub fn installed_version() -> Option<Version> {
    let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let text = std::fs::read_to_string(folder.join("release-manifest.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    Version::parse(value.get("version")?.as_str()?).ok()
}
