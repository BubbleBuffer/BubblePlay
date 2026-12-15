//! The viewer's settings: `%LOCALAPPDATA%\BubblePlay\viewer\settings.json`.
//!
//! The same record the web viewer keeps under `bubbleplay.settings` (`worker/public/settings.js`):
//! quality preset, keyboard lock, auto copy, scroll speed, default monitor and follow active
//! window, with the same defaults and the same rules for what a stored value may be. A missing
//! or unreadable file gives the defaults; a field that is not valid gives its default.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::model::ViewerSettings;

const SETTINGS_FILE_NAME: &str = "settings.json";

/// Reads and writes the settings file.
#[derive(Clone, Debug)]
pub struct ViewerSettingsStore {
    path: PathBuf,
}

impl ViewerSettingsStore {
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            path: dir.join(SETTINGS_FILE_NAME),
        }
    }

    /// `%LOCALAPPDATA%\BubblePlay\viewer\settings.json`.
    pub fn default_location() -> Result<Self> {
        Ok(Self::in_dir(&super::viewer_dir()?))
    }

    /// The stored settings; the defaults when there is no usable file.
    pub fn load(&self) -> ViewerSettings {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str::<ViewerSettings>(&text).ok())
            .unwrap_or_default()
            .normalized()
    }

    pub fn save(&self, settings: &ViewerSettings) -> Result<()> {
        let mut text = serde_json::to_string_pretty(&settings.clone().normalized())
            .context("encode the settings")?;
        text.push('\n');
        super::write_replacing(&self.path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_dir::TempDir;
    use super::*;
    use crate::model::{Quality, ScrollSpeed};

    #[test]
    fn settings_survive_a_restart_and_a_bad_file_gives_the_defaults() {
        let dir = TempDir::new("viewer-settings");
        let store = ViewerSettingsStore::in_dir(dir.path());
        assert_eq!(store.load(), ViewerSettings::default());

        let chosen = ViewerSettings {
            quality: Quality::Saver,
            scroll_speed: ScrollSpeed::Fastest,
            default_monitor: Some("DISPLAY2".into()),
            follow_window: true,
            ..ViewerSettings::default()
        };
        store.save(&chosen).expect("save");
        assert_eq!(store.load(), chosen);

        std::fs::write(dir.path().join(SETTINGS_FILE_NAME), "{ not json").expect("write");
        assert_eq!(store.load(), ViewerSettings::default());

        // A selector the web viewer would drop is dropped here too.
        let long = ViewerSettings {
            default_monitor: Some("x".repeat(129)),
            ..ViewerSettings::default()
        };
        store.save(&long).expect("save");
        assert_eq!(store.load().default_monitor, None);
    }
}
