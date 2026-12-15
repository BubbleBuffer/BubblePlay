//! The viewer's settings as the screens see them (the store keeps them in
//! `%LOCALAPPDATA%\BubblePlay\viewer\settings.json`).
//!
//! The same record the web viewer keeps under `bubbleplay.settings` (`worker/public/settings.js`):
//! quality preset, keyboard lock, auto copy, scroll speed, default monitor and follow active
//! window, with the same defaults and the same rules for what a stored value may be. A missing
//! or unreadable file gives the defaults; a field that is not valid gives its default.

use serde::{Deserialize, Serialize};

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
