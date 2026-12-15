//! The Shortcuts menu: chords the person cannot type on the remote PC themselves, sent as
//! ordinary key packets. Mirrors `SHORTCUTS` in `worker/public/chrome.js`: the keys go down in
//! order and come up in reverse, as scan-code packets when the host reads them and as VK packets
//! on a legacy host. Ctrl+Alt+Del is not offered, as on the web.

use crate::input::keyboard::{physical_key, PhysicalKey};
use crate::input::protocol::{key, scan_key};
use crate::model::Shortcut;

// (vk, scan, extended) of the keys a chord uses.
const CTRL: (u16, u16, bool) = (0xA2, 0x1D, false);
const SHIFT: (u16, u16, bool) = (0xA0, 0x2A, false);
const ALT: (u16, u16, bool) = (0xA4, 0x38, false);
const WIN: (u16, u16, bool) = (0x5B, 0x5B, true);
const ESC: (u16, u16, bool) = (0x1B, 0x01, false);
const TAB: (u16, u16, bool) = (0x09, 0x0F, false);
const F4: (u16, u16, bool) = (0x73, 0x3E, false);
const W: (u16, u16, bool) = (0x57, 0x11, false);
const T: (u16, u16, bool) = (0x54, 0x14, false);
const N: (u16, u16, bool) = (0x4E, 0x31, false);
const D: (u16, u16, bool) = (0x44, 0x20, false);

impl Shortcut {
    /// The menu, in the web viewer's order.
    pub const ALL: [Shortcut; 9] = [
        Shortcut::CloseTab,
        Shortcut::NewTab,
        Shortcut::NewWindow,
        Shortcut::ReopenTab,
        Shortcut::SwitchWindow,
        Shortcut::CloseWindow,
        Shortcut::StartMenu,
        Shortcut::ShowDesktop,
        Shortcut::TaskManager,
    ];

    fn keys(self) -> &'static [(u16, u16, bool)] {
        match self {
            Shortcut::CloseTab => &[CTRL, W],
            Shortcut::NewTab => &[CTRL, T],
            Shortcut::NewWindow => &[CTRL, N],
            Shortcut::ReopenTab => &[CTRL, SHIFT, T],
            Shortcut::SwitchWindow => &[ALT, TAB],
            Shortcut::CloseWindow => &[ALT, F4],
            Shortcut::StartMenu => &[WIN],
            Shortcut::ShowDesktop => &[WIN, D],
            Shortcut::TaskManager => &[CTRL, SHIFT, ESC],
        }
    }

    /// The packets that perform the chord: presses in order, releases in reverse. `scancode` is
    /// whether the host reads type-13 packets.
    pub fn packets(self, scancode: bool) -> Vec<Vec<u8>> {
        let keys: Vec<PhysicalKey> = self
            .keys()
            .iter()
            .filter_map(|&(vk, scan, extended)| physical_key(vk, scan, extended))
            .collect();
        let one = |physical: &PhysicalKey, up: bool| -> Vec<u8> {
            if scancode {
                return scan_key(*physical, up).to_vec();
            }
            // A legacy host knows the generic modifier VKs only.
            let vk = match physical.vk {
                0xA0 | 0xA1 => 0x10,
                0xA2 | 0xA3 => 0x11,
                0xA4 | 0xA5 => 0x12,
                vk => vk,
            };
            key(vk, up).to_vec()
        };
        keys.iter()
            .map(|physical| one(physical, false))
            .chain(keys.iter().rev().map(|physical| one(physical, true)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chord_presses_in_order_and_releases_in_reverse() {
        // Ctrl+Shift+T by scan code: Ctrl, Shift, T down; T, Shift, Ctrl up.
        let packets = Shortcut::ReopenTab.packets(true);
        assert_eq!(
            packets,
            vec![
                vec![13, 0, 0x1D, 0, 0xA2, 0],
                vec![13, 0, 0x2A, 0, 0xA0, 0],
                vec![13, 0, 0x14, 0, 0x54, 0],
                vec![13, 1, 0x14, 0, 0x54, 0],
                vec![13, 1, 0x2A, 0, 0xA0, 0],
                vec![13, 1, 0x1D, 0, 0xA2, 0],
            ]
        );
        // The Windows key is an E0 key; a legacy host gets the generic VKs.
        assert_eq!(Shortcut::StartMenu.packets(true)[0], vec![13, 2, 0x5B, 0, 0x5B, 0]);
        assert_eq!(Shortcut::CloseWindow.packets(false)[0], vec![0, 0x12, 0]);
    }
}
