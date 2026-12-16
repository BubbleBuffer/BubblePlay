//! The host's one call into Windows `SendInput`, and the input recorder for the end-to-end tests (e2e/).
//!
//! A shipped build only calls `SendInput`. With the cargo feature `test-input-sink` (only e2e/ builds it) and
//! `BUBBLEPLAY_TEST_INPUT_FILE` set, the host appends every record it would inject to that file as JSON lines and
//! reports it as delivered instead, so a host and a viewer on one machine do not feed each other's capture. The limit:
//! the host's own `SendInput` call is then not exercised. A shipped build has neither the code nor the switch name in
//! it (package.yml checks the binaries).
//!
//! While the sink is active ([`active`]) the host also stays off what a person at that desktop holds, so a test host
//! can run beside an installed BubblePlay in use: it neither reads nor writes the clipboard (`clipboard::
//! input_desktop_is_default` is false), never moves the cursor ([`set_cursor_pos`] records it instead), starts no native
//! file drop, does not focus other windows, changes no accessibility setting (no headless cursor support), does not
//! use the admin agent, and gives its devices pipe and admin-demand event names a suffix ([`name_suffix`]).

use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT};

/// True while the sink is on: the feature is compiled in and `BUBBLEPLAY_TEST_INPUT_FILE` names a file.
#[cfg(feature = "test-input-sink")]
pub(crate) fn active() -> bool {
    std::env::var_os("BUBBLEPLAY_TEST_INPUT_FILE").is_some_and(|path| !path.is_empty())
}

/// A shipped build is never in test mode.
#[cfg(not(feature = "test-input-sink"))]
pub(crate) const fn active() -> bool {
    false
}

/// The suffix of the host's own pipe and event names: empty when the sink is off, else `-` and the letters, digits,
/// `-` and `_` of `BUBBLEPLAY_TEST_PIPE_SUFFIX` (`-test` when that is unset), so two hosts, or a test host and an
/// installed one, never share a name.
pub(crate) fn name_suffix() -> String {
    #[cfg(feature = "test-input-sink")]
    if active() {
        let given: String = std::env::var("BUBBLEPLAY_TEST_PIPE_SUFFIX")
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .collect();
        return format!("-{}", if given.is_empty() { "test" } else { &given });
    }
    String::new()
}

/// `name` plus [`name_suffix`].
pub(crate) fn with_suffix(name: String) -> String {
    name + &name_suffix()
}

/// Moves the cursor to `(x, y)`; with the sink active it records the move instead and leaves the cursor alone.
pub(crate) fn set_cursor_pos(x: i32, y: i32) -> bool {
    #[cfg(feature = "test-input-sink")]
    if recorder::record_cursor(x, y) {
        return true;
    }
    // SAFETY: plain Win32 call without pointers.
    unsafe { windows::Win32::UI::WindowsAndMessaging::SetCursorPos(x, y).is_ok() }
}

/// Injects `inputs` and returns how many Windows (or the recorder) accepted.
pub(crate) fn send(inputs: &[INPUT]) -> u32 {
    #[cfg(feature = "test-input-sink")]
    if let Some(count) = recorder::record(inputs) {
        return count;
    }
    unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) }
}

#[cfg(feature = "test-input-sink")]
mod recorder {
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_KEYBOARD, INPUT_MOUSE};

    static START: OnceLock<Instant> = OnceLock::new();
    static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();

    fn file() -> Option<&'static Mutex<std::fs::File>> {
        FILE.get_or_init(|| {
            let path = std::env::var_os("BUBBLEPLAY_TEST_INPUT_FILE")?;
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()?;
            Some(Mutex::new(file))
        })
        .as_ref()
    }

    /// Records a cursor move. `false` when the switch is not set (the normal path then runs).
    pub(super) fn record_cursor(x: i32, y: i32) -> bool {
        let Some(file) = file() else { return false };
        let ms = START.get_or_init(Instant::now).elapsed().as_millis();
        if let Ok(mut guard) = file.lock() {
            let _ = writeln!(
                guard,
                "{{\"t\":{ms},\"kind\":\"cursor\",\"x\":{x},\"y\":{y}}}"
            );
            let _ = guard.flush();
        }
        true
    }

    /// Writes `inputs` to the recorder file. `None` when the switch is not set (the normal path then runs).
    pub(super) fn record(inputs: &[INPUT]) -> Option<u32> {
        let file = file()?;
        let ms = START.get_or_init(Instant::now).elapsed().as_millis();
        let mut text = String::new();
        for input in inputs {
            // SAFETY: the union member read matches the INPUT type tag.
            unsafe {
                if input.r#type == INPUT_KEYBOARD {
                    let ki = input.Anonymous.ki;
                    text.push_str(&format!(
                        "{{\"t\":{ms},\"kind\":\"key\",\"vk\":{},\"scan\":{},\"flags\":{}}}\n",
                        ki.wVk.0, ki.wScan, ki.dwFlags.0
                    ));
                } else if input.r#type == INPUT_MOUSE {
                    let mi = input.Anonymous.mi;
                    text.push_str(&format!(
                        "{{\"t\":{ms},\"kind\":\"mouse\",\"dx\":{},\"dy\":{},\"data\":{},\"flags\":{}}}\n",
                        mi.dx, mi.dy, mi.mouseData as i32, mi.dwFlags.0
                    ));
                }
            }
        }
        let mut guard = file.lock().ok()?;
        let _ = guard.write_all(text.as_bytes());
        let _ = guard.flush();
        Some(inputs.len().min(u32::MAX as usize) as u32)
    }
}
