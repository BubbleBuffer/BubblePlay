//! The host's one call into Windows `SendInput`, and the input recorder for the end-to-end tests (e2e/).
//!
//! A shipped build only calls `SendInput`. With the cargo feature `test-input-sink` (only e2e/ builds it) and
//! `BUBBLEPLAY_TEST_INPUT_FILE` set, the host appends every record it would inject to that file as JSON lines and
//! reports it as delivered instead, so a host and a viewer on one machine do not feed each other's capture. The limit:
//! the host's own `SendInput` call is then not exercised. A shipped build has neither the code nor the switch name in
//! it (package.yml checks the binaries).

use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT};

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

    /// Writes `inputs` to the recorder file. `None` when the switch is not set (the normal path then runs).
    pub(super) fn record(inputs: &[INPUT]) -> Option<u32> {
        let file = FILE
            .get_or_init(|| {
                let path = std::env::var_os("BUBBLEPLAY_TEST_INPUT_FILE")?;
                let file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .ok()?;
                Some(Mutex::new(file))
            })
            .as_ref()?;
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
