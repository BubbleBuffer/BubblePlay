//! The viewer's settings: `%LOCALAPPDATA%\BubblePlay\viewer\settings.json`.
//!
//! The same record the web viewer keeps under `bubbleplay.settings` (`worker/public/settings.js`):
//! quality preset, keyboard lock, auto copy, scroll speed, default monitor and follow active
//! window, with the same defaults and the same rules for what a stored value may be. A missing
//! or unreadable file gives the defaults; a field that is not valid gives its default.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const SETTINGS_FILE_NAME: &str = "settings.json";
/// Longest default monitor selector the web viewer keeps, in UTF-16 code units.
const MAX_SELECTOR_CHARS: usize = 128;

/// The stream quality presets of the web viewer's Quality setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    Auto,
    #[default]
    High,
    Balanced,
    Saver,
}

impl Quality {
    /// The value `media-control` carries; Auto asks for High, as the browser does.
    pub fn wire(self) -> &'static str {
        match self {
            Quality::Auto | Quality::High => "high",
            Quality::Balanced => "balanced",
            Quality::Saver => "saver",
        }
    }
}

/// The Scroll speed choices: Slow, Normal, Fast and Fastest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScrollSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
    Fastest,
}

impl ScrollSpeed {
    /// The factor the wheel deltas are multiplied by (`SCROLL_SPEEDS` in `settings.js`).
    pub fn factor(self) -> f64 {
        match self {
            ScrollSpeed::Slow => 0.5,
            ScrollSpeed::Normal => 1.0,
            ScrollSpeed::Fast => 1.5,
            ScrollSpeed::Fastest => 2.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewerSettings {
    pub quality: Quality,
    /// Capture Windows shortcuts such as Alt+Tab in fullscreen and send them to the PC.
    pub keyboard_lock: bool,
    /// Copy what the PC copies to this PC's clipboard without asking.
    pub clipboard_auto_copy: bool,
    pub scroll_speed: ScrollSpeed,
    /// The monitor selector new sessions open on; None is the host's choice.
    pub default_monitor: Option<String>,
    pub follow_window: bool,
}

impl Default for ViewerSettings {
    fn default() -> Self {
        Self {
            quality: Quality::High,
            keyboard_lock: true,
            clipboard_auto_copy: true,
            scroll_speed: ScrollSpeed::Normal,
            default_monitor: None,
            follow_window: false,
        }
    }
}

impl ViewerSettings {
    /// The record with a default monitor the web viewer would keep: not empty, at most 128
    /// UTF-16 code units.
    pub fn normalized(mut self) -> Self {
        self.default_monitor = self
            .default_monitor
            .filter(|s| !s.is_empty() && s.encode_utf16().count() <= MAX_SELECTOR_CHARS);
        self
    }
}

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
