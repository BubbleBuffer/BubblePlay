//! What the host says about the secure desktop on screen (UAC prompt, sign-in screen) and what
//! this viewer may do there. Read as `handleDesktopState` in `worker/public/receiver.js` reads it.

use serde::{Deserialize, Serialize};

/// Which secure screen is open. An absent or unknown kind is `Other`, as on the web.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SecureKind {
    /// A UAC prompt.
    Uac,
    /// The lock or sign-in screen.
    Lock,
    #[default]
    Other,
}

impl SecureKind {
    /// The wire name of `secureKind`; anything else is `Other`.
    pub fn from_wire(kind: Option<&str>) -> Self {
        match kind {
            Some("uac") => Self::Uac,
            Some("lock") => Self::Lock,
            _ => Self::Other,
        }
    }
}

/// The secure desktop on screen. `view`, `deny` and `input` are the host's `secureCapabilities`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecureDesktop {
    pub kind: SecureKind,
    /// The host can show this screen.
    pub view: bool,
    /// The host can close the prompt on request (the Deny button).
    pub deny: bool,
    /// Mouse and keyboard reach this screen.
    pub input: bool,
    /// Deny was sent and the host has not answered yet.
    pub deny_pending: bool,
    /// Why the last Deny failed, as the host or this client said.
    pub deny_error: Option<String>,
}
