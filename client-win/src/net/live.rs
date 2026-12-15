//! The settings the user can change while a session runs and that go to the host as
//! `media-control`: the quality preset and Follow active window. Mirrors `qualitySelect.onchange`,
//! `sendFollowWindow`, `applyFollowCapability` and `toggleFollowWindow` in
//! `worker/public/receiver.js`. Every method is nonblocking; the net thread takes what is queued
//! and writes it on the `/ws` socket of its epoch.

use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};

use crate::input::prefs::InputPrefs;
use crate::model::{Quality, Shortcut, ViewerSettings};

use super::config::Codec;
use super::protocol::V4_VERSION;

#[derive(Debug, Default)]
struct State {
    quality: Quality,
    quality_queued: bool,
    /// The saved choice, resent on every connect.
    follow: bool,
    follow_queued: bool,
    /// `host-capabilities.followWindow` is a number of at least 1.
    follow_capable: bool,
    /// The host's own `follow` flag from its last `monitor-list`.
    host_follow: Option<bool>,
    /// Shortcuts waiting to be sent as key packets.
    shortcuts: Vec<Shortcut>,
    /// Retry pressed: the next wait before a reconnect ends at once.
    retry: bool,
}

/// What the net thread writes next.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct LiveOutbound {
    pub(crate) quality: Option<Quality>,
    pub(crate) follow: Option<bool>,
    pub(crate) shortcuts: Vec<Shortcut>,
}

#[derive(Clone, Debug, Default)]
pub struct LiveControls {
    inner: Arc<Mutex<State>>,
    prefs: InputPrefs,
    clipboard: super::clipboard::RemoteClipboard,
    files: super::files::FileHub,
}

impl LiveControls {
    fn state(&self) -> MutexGuard<'_, State> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The saved choices a session starts with. Nothing is sent.
    pub fn initialize(&self, settings: &ViewerSettings) {
        let mut state = self.state();
        state.quality = settings.quality;
        state.follow = settings.follow_window;
        self.prefs.set_scroll(settings.scroll_speed.factor());
        self.prefs.set_keyboard_lock(settings.keyboard_lock);
        self.clipboard.set_auto_copy(settings.clipboard_auto_copy);
    }

    /// The PC's clipboard, waiting for this computer's.
    pub fn clipboard(&self) -> &super::clipboard::RemoteClipboard {
        &self.clipboard
    }

    /// File transfer with the PC.
    pub fn files(&self) -> &super::files::FileHub {
        &self.files
    }

    /// The shell's wake-up for what the session shows that no net message changes by itself.
    pub fn set_wake(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.clipboard.set_wake(wake.clone());
        self.files.set_wake(wake);
    }

    /// What the input capture reads while it runs.
    pub fn prefs(&self) -> InputPrefs {
        self.prefs.clone()
    }

    pub fn quality(&self) -> Quality {
        self.state().quality
    }

    /// The `quality` of the `media-control start` message.
    pub(crate) fn start_quality(&self) -> &'static str {
        self.state().quality.wire()
    }

    /// Queue a quality change for the running stream. False when nothing changed.
    pub fn set_quality(&self, quality: Quality) -> bool {
        let mut state = self.state();
        if state.quality == quality {
            return false;
        }
        state.quality = quality;
        state.quality_queued = true;
        true
    }

    /// Retry now instead of waiting out the pause before the next connect attempt.
    pub fn request_retry(&self) {
        self.state().retry = true;
    }

    /// Whether Retry was pressed since the last call, and clears it.
    pub(crate) fn take_retry(&self) -> bool {
        std::mem::take(&mut self.state().retry)
    }

    /// Queue a chord from the Shortcuts menu.
    pub fn send_shortcut(&self, shortcut: Shortcut) {
        self.state().shortcuts.push(shortcut);
    }

    /// Whether the host offers Follow active window.
    pub fn follow_available(&self) -> bool {
        self.state().follow_capable
    }

    /// What the switch shows: the host's last word, else the saved choice.
    pub fn follow_shown(&self) -> bool {
        let state = self.state();
        state.host_follow.unwrap_or(state.follow)
    }

    /// Flip the switch. Ignored unless the host offers it. Returns the new saved choice.
    pub fn toggle_follow(&self) -> Option<bool> {
        let mut state = self.state();
        if !state.follow_capable {
            return None;
        }
        state.follow = !state.host_follow.unwrap_or(state.follow);
        state.host_follow = None;
        state.follow_queued = true;
        Some(state.follow)
    }

    /// `host-capabilities`: a new host session starts with follow off until told, and a saved
    /// "on" is sent again.
    pub(crate) fn host_capabilities(&self, follow_window: &Value) {
        let mut state = self.state();
        state.follow_capable = follow_window.as_u64().is_some_and(|version| version >= 1);
        state.host_follow = None;
        state.follow_queued = state.follow_capable && state.follow;
    }

    /// The `follow` flag of a valid `monitor-list`.
    pub(crate) fn host_follow(&self, follow: Option<bool>) {
        if follow.is_some() {
            self.state().host_follow = follow;
        }
    }

    /// The socket ended: the next host session announces its capabilities again.
    pub(crate) fn epoch_restart(&self) {
        let mut state = self.state();
        state.follow_capable = false;
        state.host_follow = None;
        state.follow_queued = false;
        state.quality_queued = false;
        state.shortcuts.clear();
        drop(state);
        self.clipboard.epoch_restart();
    }

    pub(crate) fn take(&self) -> LiveOutbound {
        let mut state = self.state();
        LiveOutbound {
            quality: std::mem::take(&mut state.quality_queued).then_some(state.quality),
            follow: std::mem::take(&mut state.follow_queued).then_some(state.follow),
            shortcuts: std::mem::take(&mut state.shortcuts),
        }
    }
}

/// The user's quality choice for the running stream, as `qualitySelect.onchange` sends it.
pub(crate) fn quality_message(
    epoch: &str,
    codec: Codec,
    stream_mode: &str,
    quality: Quality,
) -> String {
    json!({
        "type": "media-control",
        "action": "quality",
        "protocol": V4_VERSION,
        "epoch": epoch,
        "codec": codec.wire_name(),
        "streamMode": stream_mode,
        "reason": "user-preset",
        "quality": quality.wire(),
    })
    .to_string()
}

/// The Follow active window choice, as `sendFollowWindow` sends it.
pub(crate) fn follow_message(epoch: &str, follow: bool) -> String {
    json!({
        "type": "media-control",
        "action": "follow",
        "follow": follow,
        "protocol": V4_VERSION,
        "epoch": epoch,
        "reason": "user-follow",
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_needs_the_host_and_is_resent_on_every_connect() {
        let live = LiveControls::default();
        live.initialize(&ViewerSettings {
            follow_window: true,
            ..ViewerSettings::default()
        });
        // Without the host's capability nothing is shown or sent.
        assert_eq!(live.toggle_follow(), None);
        assert_eq!(live.take(), LiveOutbound::default());

        // The capability arrives: the saved "on" is sent again.
        live.host_capabilities(&json!(1));
        assert!(live.follow_available());
        assert_eq!(live.take().follow, Some(true));

        // The host's own word wins over the saved choice until the user flips it.
        live.host_follow(Some(false));
        assert!(!live.follow_shown());
        assert_eq!(live.toggle_follow(), Some(true));
        assert_eq!(live.take().follow, Some(true));

        // A new socket forgets the capability.
        live.epoch_restart();
        assert!(!live.follow_available());
    }

    #[test]
    fn retry_ends_one_wait_and_is_forgotten() {
        let live = LiveControls::default();
        assert!(!live.take_retry());
        live.request_retry();
        assert!(live.take_retry());
        assert!(!live.take_retry());
    }

    #[test]
    fn a_quality_change_is_sent_once_with_the_wire_names() {
        let live = LiveControls::default();
        assert!(live.set_quality(Quality::Auto));
        assert!(!live.set_quality(Quality::Auto));
        assert_eq!(live.take().quality, Some(Quality::Auto));
        assert_eq!(live.take().quality, None);
        // Auto asks for high, as the browser does.
        let sent: Value =
            serde_json::from_str(&quality_message("e", Codec::H264, "work", Quality::Auto)).unwrap();
        assert_eq!(sent["quality"], "high");
        assert_eq!(sent["reason"], "user-preset");
        assert_eq!(live.start_quality(), "high");
    }
}
