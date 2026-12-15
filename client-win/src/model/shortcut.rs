//! The chords of the Shortcuts menu, as the screens name them.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shortcut {
    CloseTab,
    NewTab,
    NewWindow,
    ReopenTab,
    SwitchWindow,
    CloseWindow,
    StartMenu,
    ShowDesktop,
    TaskManager,
}
