//! The reserved chords (Ctrl+Alt+Shift+Z, Q and M), registered with Windows so they work while
//! the keyboard hook is not running. The hook catches the same chords in `chords.rs`.

use windows::Win32::{
    Foundation::HWND,
    UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    },
};

use super::chords::Escape;

/// The hotkey id, its key, and what it asks for.
const HOTKEYS: [(i32, u32, Escape); 3] = [
    (0x4250, 0x5a, Escape::Toggle),
    (0x4251, 0x51, Escape::Quit),
    (0x4252, 0x4d, Escape::Mode),
];

/// Registers every chord, or none when one is taken.
pub(super) fn register(hwnd: HWND) -> windows::core::Result<()> {
    let modifiers = MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
    for (id, key, _) in HOTKEYS {
        if let Err(error) = unsafe { RegisterHotKey(Some(hwnd), id, modifiers, key) } {
            unregister(hwnd);
            return Err(error);
        }
    }
    Ok(())
}

pub(super) fn unregister(hwnd: HWND) {
    for (id, _, _) in HOTKEYS {
        unsafe { UnregisterHotKey(Some(hwnd), id) }.ok();
    }
}

/// What a `WM_HOTKEY` id asks for, with the key that ends the chord.
pub(super) fn escape_of(id: i32) -> Option<(Escape, u16)> {
    HOTKEYS
        .iter()
        .find(|(hotkey, _, _)| *hotkey == id)
        .map(|(_, key, escape)| (*escape, *key as u16))
}
