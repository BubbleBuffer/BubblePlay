//! The PC's clipboard on this computer: the host sends `clipboard` (text) and `clipboard-image`
//! (PNG as base64) chunks as sealed control messages. This keeps the latest one as pending,
//! writes it to the Windows clipboard on its own while Auto copy is on and this app is in front,
//! and otherwise waits for the Copy remote clipboard button. Mirrors `ClipboardReceiver`
//! (`worker/public/input.js`), `RemoteClipboardWriter` (`remote-clipboard.js`) and
//! `receiveRemoteClipboard` (`receiver.js`), with the same limits. Clipboard contents are never
//! logged.

use std::sync::{Arc, Mutex, MutexGuard};

use base64::Engine;
use serde_json::Value;

/// Text over this many bytes is dropped.
const MAX_TEXT_BYTES: usize = 1024 * 1024;
/// One chunk's text, in UTF-8 bytes.
const CHUNK_BYTES: usize = 32 * 1024;
const MAX_TEXT_CHUNKS: u64 = 64;
const MAX_IMAGE_CHUNKS: u64 = 342;
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// Base64 length of the largest image.
const MAX_IMAGE_WIRE_BYTES: usize = MAX_IMAGE_BYTES.div_ceil(3) * 4;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// The shell's wake-up after the pending state changed.
type Wake = Arc<dyn Fn() + Send + Sync>;

/// What the PC copied.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Content {
    Text(String),
    Png(Vec<u8>),
}

impl std::fmt::Debug for Content {
    /// Never shows the contents.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => write!(f, "Text({} bytes)", text.len()),
            Self::Png(data) => write!(f, "Png({} bytes)", data.len()),
        }
    }
}

/// Chunks of one snapshot, in order. A chunk that breaks a rule resets it.
#[derive(Debug, Default)]
struct Reassembly {
    id: u64,
    next: u64,
    count: u64,
    image: bool,
    parts: String,
    started: bool,
}

impl Reassembly {
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// One `clipboard` or `clipboard-image` message; the finished content once its last chunk is in.
    fn push(&mut self, value: &Value) -> Option<Content> {
        let image = value["type"] == "clipboard-image";
        let Some((id, index, count, text)) = chunk_fields(value, image) else {
            self.reset();
            return None;
        };
        if index == 0 {
            self.reset();
            self.id = id;
            self.count = count;
            self.image = image;
            self.started = true;
        } else if !self.started
            || id != self.id
            || count != self.count
            || index != self.next
            || image != self.image
        {
            self.reset();
            return None;
        }
        self.parts.push_str(text);
        self.next = index + 1;
        let limit = if image {
            MAX_IMAGE_WIRE_BYTES
        } else {
            MAX_TEXT_BYTES
        };
        if self.parts.len() > limit {
            self.reset();
            return None;
        }
        if self.next < self.count {
            return None;
        }
        let complete = std::mem::take(&mut self.parts);
        self.reset();
        if image {
            png_content(&complete)
        } else {
            Some(Content::Text(complete))
        }
    }
}

/// The checked fields of one chunk: id, index, count and text.
fn chunk_fields(value: &Value, image: bool) -> Option<(u64, u64, u64, &str)> {
    if value["protocol"] != 1 {
        return None;
    }
    let id = value["id"]
        .as_u64()
        .filter(|id| *id <= u64::from(u32::MAX))?;
    let index = value["index"].as_u64()?;
    let count = value["count"].as_u64()?;
    let text = value["text"].as_str()?;
    let mime_ok = if image {
        value["mimeType"] == "image/png"
    } else {
        value.get("mimeType").is_none()
    };
    let max_count = if image {
        MAX_IMAGE_CHUNKS
    } else {
        MAX_TEXT_CHUNKS
    };
    let base64_ok = !image || is_base64(text);
    (mime_ok
        && count >= 1
        && count <= max_count
        && index < count
        && text.len() <= CHUNK_BYTES
        && base64_ok)
        .then_some((id, index, count, text))
}

/// `^[A-Za-z0-9+/]*={0,2}$`
fn is_base64(text: &str) -> bool {
    let body = text.trim_end_matches('=');
    text.len() - body.len() <= 2
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
}

/// A decoded PNG with its signature and first header chunk checked, no more than 16 million pixels.
fn png_content(encoded: &str) -> Option<Content> {
    let data = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    if data.len() < 33 || data.len() > MAX_IMAGE_BYTES || data[..8] != PNG_SIGNATURE {
        return None;
    }
    let word = |at: usize| u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    if word(8) != 13 || word(12) != 0x4948_4452 {
        return None;
    }
    let (width, height) = (u64::from(word(16)), u64::from(word(20)));
    (width != 0 && height != 0 && width * height <= MAX_PIXELS).then_some(Content::Png(data))
}

struct State {
    /// `input-capabilities` said the host syncs the clipboard.
    capable: bool,
    secure: bool,
    auto_copy: bool,
    receiver: Reassembly,
    pending: Option<Content>,
    /// Counts what was received, so a write that finishes late cannot clear a newer copy.
    version: u64,
    wake: Option<Wake>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            capable: false,
            secure: false,
            auto_copy: true,
            receiver: Reassembly::default(),
            pending: None,
            version: 0,
            wake: None,
        }
    }
}

/// Shared by the net thread (messages in) and the UI thread (button, setting). Clones share one state.
#[derive(Clone, Default)]
pub struct RemoteClipboard {
    inner: Arc<Mutex<State>>,
}

impl std::fmt::Debug for RemoteClipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RemoteClipboard")
    }
}

impl RemoteClipboard {
    fn state(&self) -> MutexGuard<'_, State> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Runs `change` under the lock, then wakes the shell when it says something changed.
    fn update<T>(&self, change: impl FnOnce(&mut State) -> (T, bool)) -> T {
        let (value, wake) = {
            let mut state = self.state();
            let (value, changed) = change(&mut state);
            (value, changed.then(|| state.wake.clone()).flatten())
        };
        if let Some(wake) = wake {
            wake();
        }
        value
    }

    pub(crate) fn set_wake(&self, wake: Wake) {
        self.state().wake = Some(wake);
    }

    /// The saved Auto copy choice. Turning it on writes what is waiting, if this app is in front.
    pub fn set_auto_copy(&self, on: bool) {
        self.state().auto_copy = on;
        if on {
            self.write_if_in_front();
        }
    }

    /// Whether a clipboard from the PC waits for the button.
    pub fn pending(&self) -> bool {
        self.state().pending.is_some()
    }

    /// `input-capabilities`: losing the capability clears what was received.
    pub(crate) fn set_capable(&self, capable: bool) {
        self.update(|state| {
            state.capable = capable;
            if capable {
                return ((), false);
            }
            let had = state.pending.is_some();
            clear(state);
            ((), had)
        });
    }

    /// The secure desktop is on screen: nothing is received, and what was received is dropped.
    pub(crate) fn set_secure(&self, secure: bool) {
        self.update(|state| {
            state.secure = secure;
            if !secure {
                return ((), false);
            }
            let had = state.pending.is_some();
            clear(state);
            ((), had)
        });
    }

    /// The connection ended: nothing carries over to the next one.
    pub(crate) fn epoch_restart(&self) {
        self.update(|state| {
            let had = state.pending.is_some();
            state.capable = false;
            clear(state);
            ((), had)
        });
    }

    /// One `clipboard` or `clipboard-image` message from the PC.
    pub(crate) fn receive(&self, value: &Value) {
        let received = self.update(|state| {
            if !state.capable || state.secure {
                return (false, false);
            }
            match state.receiver.push(value) {
                Some(content) => {
                    state.version += 1;
                    state.pending = Some(content);
                    (true, true)
                }
                None => (false, false),
            }
        });
        if received && self.state().auto_copy {
            self.write_if_in_front();
        }
    }

    /// The button: put the latest clipboard from the PC on this computer's clipboard.
    pub fn copy_now(&self) -> bool {
        self.write_pending()
    }

    fn write_if_in_front(&self) {
        if os::app_in_front() {
            self.write_pending();
        }
    }

    fn write_pending(&self) -> bool {
        let (content, version) = {
            let state = self.state();
            match &state.pending {
                Some(content) => (content.clone(), state.version),
                None => return false,
            }
        };
        if os::write(&content).is_err() {
            return false;
        }
        self.update(|state| {
            let done = state.version == version && state.pending.is_some();
            if done {
                state.pending = None;
            }
            (done, done)
        })
    }
}

fn clear(state: &mut State) {
    state.pending = None;
    state.version += 1;
    state.receiver.reset();
}

#[cfg(windows)]
mod os {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowThreadProcessId,
        HWND_MESSAGE, WINDOW_EX_STYLE, WS_POPUP,
    };

    use super::Content;

    /// A failure here leaves nothing to undo.
    fn ignore<T, E>(_result: Result<T, E>) {}

    /// Whether the window in front belongs to this process.
    pub(super) fn app_in_front() -> bool {
        // SAFETY: both calls only read process state.
        unsafe {
            let front = GetForegroundWindow();
            if front.0.is_null() {
                return false;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(front, Some(&mut pid));
            pid == GetCurrentProcessId()
        }
    }

    /// Replaces the clipboard with `content`: CF_UNICODETEXT, or the registered "PNG" format.
    pub(super) fn write(content: &Content) -> Result<(), ()> {
        // SAFETY: the owner window is created and destroyed here, and every handle given to the
        // clipboard is moved memory that is not touched afterwards.
        unsafe {
            // An owner is needed: EmptyClipboard on a clipboard opened with no owner makes
            // SetClipboardData fail.
            let owner = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .map_err(|_| ())?;
            let result = open(owner).and_then(|()| {
                let result = fill(content);
                ignore(CloseClipboard());
                result
            });
            ignore(DestroyWindow(owner));
            result
        }
    }

    /// Another program may hold the clipboard for a moment.
    unsafe fn open(owner: HWND) -> Result<(), ()> {
        for _ in 0..10 {
            if OpenClipboard(Some(owner)).is_ok() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err(())
    }

    unsafe fn fill(content: &Content) -> Result<(), ()> {
        EmptyClipboard().map_err(|_| ())?;
        match content {
            Content::Text(text) => {
                let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
                let bytes = wide
                    .iter()
                    .flat_map(|unit| unit.to_le_bytes())
                    .collect::<Vec<u8>>();
                put(CF_UNICODETEXT.0 as u32, &bytes)
            }
            Content::Png(data) => {
                let format = RegisterClipboardFormatW(w!("PNG"));
                if format == 0 {
                    return Err(());
                }
                put(format, data)
            }
        }
    }

    unsafe fn put(format: u32, bytes: &[u8]) -> Result<(), ()> {
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|_| ())?;
        let target = GlobalLock(memory).cast::<u8>();
        if target.is_null() {
            ignore(GlobalFree(Some(memory)));
            return Err(());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
        ignore(GlobalUnlock(memory));
        // On success the system owns the memory.
        if SetClipboardData(format, Some(HANDLE(memory.0))).is_err() {
            ignore(GlobalFree(Some(memory)));
            return Err(());
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod os {
    use super::Content;

    pub(super) fn app_in_front() -> bool {
        false
    }

    pub(super) fn write(_: &Content) -> Result<(), ()> {
        Err(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(id: u64, index: u64, count: u64, text: &str) -> Value {
        json!({"type": "clipboard", "protocol": 1, "id": id, "index": index, "count": count, "text": text})
    }

    fn image(id: u64, index: u64, count: u64, text: &str) -> Value {
        json!({"type": "clipboard-image", "protocol": 1, "id": id, "index": index,
            "count": count, "text": text, "mimeType": "image/png"})
    }

    fn png(width: u32, height: u32) -> String {
        let mut data = PNG_SIGNATURE.to_vec();
        data.extend_from_slice(&13u32.to_be_bytes());
        data.extend_from_slice(b"IHDR");
        data.extend_from_slice(&width.to_be_bytes());
        data.extend_from_slice(&height.to_be_bytes());
        data.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        base64::engine::general_purpose::STANDARD.encode(data)
    }

    #[test]
    fn chunks_are_reassembled_under_the_web_viewers_rules() {
        let mut receiver = Reassembly::default();
        // In order, split text arrives whole.
        assert_eq!(receiver.push(&text(1, 0, 2, "ab")), None);
        assert_eq!(
            receiver.push(&text(1, 1, 2, "cd")),
            Some(Content::Text("abcd".into()))
        );
        // A gap, another id, a changed count or a different kind resets, and the rest is lost.
        for second in [
            text(1, 2, 3, "x"),
            text(2, 1, 2, "x"),
            text(1, 1, 3, "x"),
            image(1, 1, 2, "AAAA"),
        ] {
            assert_eq!(receiver.push(&text(1, 0, 2, "ab")), None);
            assert_eq!(receiver.push(&second), None);
            assert_eq!(receiver.push(&text(1, 1, 2, "cd")), None, "{second}");
        }
        // Fields the web viewer refuses.
        let mut with_mime = text(1, 0, 1, "a");
        with_mime["mimeType"] = json!("text/plain");
        let mut bad_protocol = text(1, 0, 1, "a");
        bad_protocol["protocol"] = json!(2);
        for bad in [
            with_mime,
            bad_protocol,
            text(1, 0, 65, "a"),
            text(1, 0, 0, "a"),
            text(1, 2, 2, "a"),
            text(u64::from(u32::MAX) + 1, 0, 1, "a"),
            text(1, 0, 1, &"a".repeat(CHUNK_BYTES + 1)),
            json!({"type": "clipboard", "protocol": 1, "id": 1, "index": 0, "count": 1}),
        ] {
            assert_eq!(receiver.push(&bad), None, "{bad}");
        }
        assert_eq!(
            receiver.push(&text(1, 0, 1, "ok")),
            Some(Content::Text("ok".into()))
        );
        // The whole text may not pass 1 MiB: 33 chunks of 32 KiB do.
        let piece = "a".repeat(CHUNK_BYTES);
        let mut last = None;
        for index in 0..33 {
            last = receiver.push(&text(7, index, 33, &piece));
        }
        assert_eq!(last, None);
    }

    #[test]
    fn images_must_be_small_valid_pngs() {
        let mut receiver = Reassembly::default();
        let good = png(4, 3);
        let Some(Content::Png(data)) = receiver.push(&image(1, 0, 1, &good)) else {
            panic!("a valid png is kept");
        };
        assert_eq!(data.len(), 33);
        for bad in [
            png(0, 3),
            png(5000, 5000),
            base64::engine::general_purpose::STANDARD
                .encode(b"not a png at all, not a png at all."),
            "A=A=".to_owned(),
            "AAAA!".to_owned(),
        ] {
            assert_eq!(receiver.push(&image(1, 0, 1, &bad)), None, "{bad}");
        }
    }

    #[test]
    fn nothing_is_kept_without_the_capability_or_on_the_secure_desktop() {
        let clipboard = RemoteClipboard::default();
        clipboard.set_auto_copy(false);
        clipboard.receive(&text(1, 0, 1, "early"));
        assert!(!clipboard.pending());
        clipboard.set_capable(true);
        clipboard.receive(&text(1, 0, 1, "kept"));
        assert!(clipboard.pending());
        clipboard.set_secure(true);
        assert!(!clipboard.pending());
        clipboard.receive(&text(2, 0, 1, "secret"));
        assert!(!clipboard.pending());
        clipboard.set_secure(false);
        clipboard.receive(&text(3, 0, 1, "again"));
        assert!(clipboard.pending());
        clipboard.set_capable(false);
        assert!(!clipboard.pending());
    }
}
