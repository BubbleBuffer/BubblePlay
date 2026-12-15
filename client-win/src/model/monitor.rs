use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Monitor {
    /// The host's id for this monitor, sent back when it is picked.
    #[serde(default)]
    pub selector: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    /// Position in the host's desktop, for the monitor map.
    pub x: i32,
    pub y: i32,
    pub primary: bool,
}
