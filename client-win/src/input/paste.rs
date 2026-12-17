//! Ctrl+V while the PC has the keyboard: files, an image or text on this computer's clipboard go
//! to the PC (which pastes them) when they were copied after the PC's own last copy, and the key is
//! kept from it. A plain Ctrl+C or Ctrl+X that goes to the PC is reported, so a Ctrl+V right after
//! it pastes the PC's copy. Every key the capture forwards passes through [`PasteGate::takes`], in
//! Work and in Game mode alike.

use std::sync::Arc;

use super::hook::KeyEvent;
use super::SessionInput;

/// Called at a plain Ctrl+V: whether the clipboard held something it took, so the PC does not
/// also paste its own clipboard.
pub type PasteTake = Arc<dyn Fn() -> bool + Send + Sync>;

/// Called when a plain Ctrl+C or Ctrl+X goes to the PC.
pub type CopySent = Arc<dyn Fn() + Send + Sync>;

/// The two hooks of the paste gate.
#[derive(Clone)]
pub struct Paste {
    pub take: PasteTake,
    pub copy_sent: CopySent,
}

const V: u16 = 0x56;
const C: u16 = 0x43;
const X: u16 = 0x58;

#[derive(Default)]
pub(super) struct PasteGate {
    take: Option<PasteTake>,
    copy_sent: Option<CopySent>,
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
            C | X if !key.up && self.plain() => {
                if let Some(copy_sent) = &self.copy_sent {
                    copy_sent();
                }
            }
            _ => {}
        }
        false
    }

    fn plain(&self) -> bool {
        self.ctrl.contains(&true) && !self.other.contains(&true)
    }

    fn v(&mut self, key: KeyEvent) -> bool {
        if self.swallowing {
            self.swallowing = !key.up;
            return true;
        }
        if key.up || !self.plain() {
            return false;
        }
        self.swallowing = self.take.as_ref().is_some_and(|take| take());
        self.swallowing
    }
}

impl SessionInput {
    /// Ctrl+V sends the local clipboard through `paste.take`.
    pub fn with_paste(mut self, paste: Paste) -> Self {
        self.paste.take = Some(paste.take);
        self.paste.copy_sent = Some(paste.copy_sent);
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
    fn only_a_plain_ctrl_v_with_something_to_paste_is_kept_and_a_plain_copy_key_is_reported() {
        let calls = Arc::new(AtomicU32::new(0));
        let has = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let take: PasteTake = {
            let (calls, has) = (calls.clone(), has.clone());
            Arc::new(move || {
                calls.fetch_add(1, Ordering::Relaxed);
                has.load(Ordering::Relaxed)
            })
        };
        let copies = Arc::new(AtomicU32::new(0));
        let copy_sent: CopySent = {
            let copies = copies.clone();
            Arc::new(move || {
                copies.fetch_add(1, Ordering::Relaxed);
            })
        };
        let mut gate = PasteGate { take: Some(take), copy_sent: Some(copy_sent), ..PasteGate::default() };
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
        // Only a plain Ctrl+C or Ctrl+X is reported, and it still goes to the PC.
        assert!(
            !gate.takes(key(C, false)) && !gate.takes(key(X, false)) && !gate.takes(key(C, true))
        );
        assert_eq!(copies.load(Ordering::Relaxed), 2);
        assert!(!gate.takes(key(0xa0, false)) && !gate.takes(key(C, false)));
        assert_eq!(copies.load(Ordering::Relaxed), 2);
        assert!(
            !gate.takes(key(0xa0, true))
                && !gate.takes(key(0xa2, true))
                && !gate.takes(key(C, false))
        );
        assert_eq!(copies.load(Ordering::Relaxed), 2, "no Ctrl, no copy");
    }
}
