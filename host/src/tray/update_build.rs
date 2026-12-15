//! The few places where the update-test build (feature `update-test`, see `update_test`) differs from a release
//! build: which version is running, which keys are trusted and how the installer is started.

use std::path::Path;

use bp_update::{TrustedKey, Version};

#[cfg(not(feature = "update-test"))]
use super::update_keys::trusted_keys;
#[cfg(feature = "update-test")]
use super::{update_keys::trusted_keys, update_test};

/// The version this build is, from the repository's VERSION file (build.rs).
#[cfg(not(feature = "update-test"))]
pub(super) fn running_version() -> Option<Version> {
    Version::parse(option_env!("BUBBLEPLAY_VERSION")?).ok()
}

/// The update end-to-end build reads the installed package's version instead.
#[cfg(feature = "update-test")]
pub(super) fn running_version() -> Option<Version> {
    update_test::installed_version()
}

#[cfg(not(feature = "update-test"))]
pub(super) const INSTALLER_ARGS: [&str; 2] = ["/SILENT", "/NORESTART"];
/// A failed setup must not wait for a click on a runner nobody sits at.
#[cfg(feature = "update-test")]
pub(super) const INSTALLER_ARGS: [&str; 3] = ["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART"];

#[cfg(not(feature = "update-test"))]
pub(super) fn keys_for(_data: &Path) -> Vec<TrustedKey> {
    trusted_keys()
}

/// The release keys plus the test key named in `test-source.json`, if any.
#[cfg(feature = "update-test")]
pub(super) fn keys_for(data: &Path) -> Vec<TrustedKey> {
    tracing::warn!("{}: this tray also trusts a test key", update_test::MARKER);
    let mut keys = trusted_keys();
    keys.extend(update_test::load(&data.join("update")).map(|source| source.key));
    keys
}
