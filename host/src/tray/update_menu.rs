//! The tray menu lines of the self-update: the offer near the top and the settings in More.

use crate::logic::MenuEntry;

use super::{CMD_UPDATE_APPLY, CMD_UPDATE_AUTO, CMD_UPDATE_CHECK};

/// What the tray menu needs from the updater.
#[derive(Debug, Clone, Default)]
pub struct UpdateMenu {
    pub enabled: bool,
    pub ready: Option<String>,
    pub busy: bool,
    pub auto_check: bool,
}

/// The update lines of the tray menu: the offer on top, the settings first in More.
pub fn decorate(mut entries: Vec<MenuEntry>, menu: &UpdateMenu) -> Vec<MenuEntry> {
    if !menu.enabled {
        return entries;
    }
    if let Some(version) = &menu.ready {
        entries.insert(
            1,
            MenuEntry::Item {
                id: CMD_UPDATE_APPLY,
                text: format!("Update to {version} and restart..."),
                enabled: true,
                checked: false,
                default: false,
            },
        );
    }
    let item = |id, text: &str, enabled, checked| MenuEntry::Item {
        id,
        text: text.to_owned(),
        enabled,
        checked,
        default: false,
    };
    for entry in &mut entries {
        if let MenuEntry::Submenu { text, entries } = entry {
            if text == "More" {
                let head = [
                    item(
                        CMD_UPDATE_AUTO,
                        "Check for updates automatically",
                        true,
                        menu.auto_check,
                    ),
                    item(CMD_UPDATE_CHECK, "Check for updates now", !menu.busy, false),
                    MenuEntry::Separator,
                ];
                entries.splice(0..0, head);
            }
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::super::Config;
    use super::*;

    fn base() -> Vec<MenuEntry> {
        vec![
            MenuEntry::Item {
                id: 15,
                text: "Open BubblePlay".into(),
                enabled: true,
                checked: false,
                default: true,
            },
            MenuEntry::Separator,
            MenuEntry::Submenu {
                text: "More".into(),
                entries: vec![MenuEntry::Separator],
            },
        ]
    }

    #[test]
    fn the_menu_offers_a_ready_update_and_the_settings_only_when_updating_is_on() {
        let off = decorate(base(), &UpdateMenu::default());
        assert_eq!(off, base());
        let menu = UpdateMenu {
            enabled: true,
            ready: Some("0.2.0".into()),
            busy: false,
            auto_check: true,
        };
        let on = decorate(base(), &menu);
        assert!(
            matches!(&on[1], MenuEntry::Item { id: CMD_UPDATE_APPLY, text, .. } if text.contains("0.2.0"))
        );
        let MenuEntry::Submenu { entries, .. } = &on[3] else {
            panic!("More submenu")
        };
        assert!(matches!(
            &entries[0],
            MenuEntry::Item {
                id: CMD_UPDATE_AUTO,
                checked: true,
                ..
            }
        ));
        assert!(matches!(
            &entries[1],
            MenuEntry::Item {
                id: CMD_UPDATE_CHECK,
                enabled: true,
                ..
            }
        ));
        let idle = decorate(
            base(),
            &UpdateMenu {
                enabled: true,
                ..UpdateMenu::default()
            },
        );
        assert!(idle.iter().all(|e| !matches!(
            e,
            MenuEntry::Item {
                id: CMD_UPDATE_APPLY,
                ..
            }
        )));
    }

    #[test]
    fn a_missing_or_partial_config_means_checking_is_on() {
        assert!(Config::default().auto_check);
        assert!(serde_json::from_str::<Config>("{}").is_ok_and(|c| c.auto_check));
        assert!(
            serde_json::from_str::<Config>(r#"{"autoCheck":false}"#).is_ok_and(|c| !c.auto_check)
        );
    }
}
