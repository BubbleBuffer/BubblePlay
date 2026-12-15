//! The setting actions: which field of the saved [`ViewerSettings`] each one changes.

use bubbleplay_client::model::{Action, ViewerSettings};

/// Applies a setting action to `settings`. False for any other action.
pub fn apply(settings: &mut ViewerSettings, action: &Action) -> bool {
    match action {
        Action::SetQuality(quality) => settings.quality = *quality,
        Action::SetKeyboardLock(on) => settings.keyboard_lock = *on,
        Action::SetAutoCopy(on) => settings.clipboard_auto_copy = *on,
        Action::SetScrollSpeed(speed) => settings.scroll_speed = *speed,
        Action::SetDefaultMonitor(selector) => settings.default_monitor = selector.clone(),
        Action::SetFollowWindow(on) => settings.follow_window = *on,
        _ => return false,
    }
    *settings = std::mem::take(settings).normalized();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use bubbleplay_client::model::{Quality, ScrollSpeed};

    #[test]
    fn each_setting_action_changes_its_own_field_and_no_other_action_does() {
        let mut settings = ViewerSettings::default();
        assert!(apply(&mut settings, &Action::SetQuality(Quality::Saver)));
        assert!(apply(&mut settings, &Action::SetScrollSpeed(ScrollSpeed::Fast)));
        assert!(apply(&mut settings, &Action::SetFollowWindow(true)));
        assert!(apply(&mut settings, &Action::SetDefaultMonitor(Some("D2".into()))));
        assert_eq!(
            settings,
            ViewerSettings {
                quality: Quality::Saver,
                scroll_speed: ScrollSpeed::Fast,
                follow_window: true,
                default_monitor: Some("D2".into()),
                ..ViewerSettings::default()
            }
        );
        // A selector the browser would not keep is not kept.
        assert!(apply(&mut settings, &Action::SetDefaultMonitor(Some(String::new()))));
        assert_eq!(settings.default_monitor, None);
        assert!(!apply(&mut settings, &Action::Disconnect));
    }
}
