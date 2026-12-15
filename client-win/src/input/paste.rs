//! Ctrl+V while the PC has the keyboard: files or an image on this computer's clipboard go to the
//! PC (which saves and pastes them), and the key is kept from it. Every key the capture forwards
//! passes through [`PasteGate::takes`], in Work and in Game mode alike.

use std::sync::Arc;

use super::hook::KeyEvent;
use super::SessionInput;

/// Called at a plain Ctrl+V: whether the clipboard held something it took, so the PC does not
/// also paste its own clipboard.
pub type PasteTake = Arc<dyn Fn() -> bool + Send + Sync>;

const CTRL: u8 = 1;
const OTHER: u8 = 2;
const V: u16 = 0x56;

#[derive(Default)]
pub(super) struct PasteGate {
    take: Option<PasteTake>,
    /// Left and right Ctrl, and any of Shift, Alt and Windows, as far as the forwarded keys say.
    ctrl: [bool; 2],
    other: [bool; 6],
    /// The V that was taken is still down, so its repeats and release stay with the app too.
    swallowing: bool,
}

impl PasteGate {
    /// Whether this forwarded key is kept from the PC.
    pub(super) fn takes(&mut self, key: KeyEvent) -> bool {
        let down = !key.up;
        match key.vk {
            0x11 => self.ctrl = [down; 2],
            0xa2 => self.ctrl[0] = down,
            0xa3 => self.ctrl[1] = down,
            0x10 | 0xa0 | 0xa1 => self.other[0] = down,
            0x12 | 0xa4 | 0xa5 => self.other[1] = down,
            0x5b | 0x5c => self.other[2] = down,
            V => return self.v(key),
            _ => {}
        }
        false
    }

    fn v(&mut self, key: KeyEvent) -> bool {
        if self.swallowing {
            self.swallowing = !key.up;
            return true;
        }
        let plain = self.ctrl.contains(&true) && !self.other.contains(&true);
        if key.up || !plain {
            return false;
        }
        self.swallowing = self.take.as_ref().is_some_and(|take| take());
        self.swallowing
    }
}

impl SessionInput {
    /// Ctrl+V sends files or an image from the local clipboard through `take`.
    pub fn with_paste(mut self, take: PasteTake) -> Self {
        self.paste.take = Some(take);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn key(vk: u16, up: bool) -> KeyEvent {
        KeyEvent { vk, up, ..KeyEvent::default() }
    }

    #[test]
    fn only_a_plain_ctrl_v_with_something_to_paste_is_kept_from_the_pc() {
        let calls = Arc::new(AtomicU32::new(0));
        let has = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let take: PasteTake = {
            let (calls, has) = (calls.clone(), has.clone());
            Arc::new(move || {
                calls.fetch_add(1, Ordering::Relaxed);
                has.load(Ordering::Relaxed)
            })
        };
        let mut gate = PasteGate { take: Some(take), ..PasteGate::default() };
        // Plain V and Ctrl+Shift+V are never asked about.
        assert!(!gate.takes(key(V, false)) && !gate.takes(key(V, true)));
        assert!(!gate.takes(key(0xa2, false)) && !gate.takes(key(0xa0, false)));
        assert!(!gate.takes(key(V, false)) && !gate.takes(key(V, true)));
        assert!(!gate.takes(key(0xa0, true)));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        // Ctrl+V with files: taken, with its repeats and its release; Ctrl itself still goes.
        assert!(gate.takes(key(V, false)));
        assert!(gate.takes(key(V, false)) && gate.takes(key(V, true)));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(!gate.takes(key(0xa2, true)));
        // Nothing to paste: the key goes to the PC.
        has.store(false, Ordering::Relaxed);
        assert!(!gate.takes(key(0xa2, false)));
        assert!(!gate.takes(key(V, false)) && !gate.takes(key(V, true)));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }
}
