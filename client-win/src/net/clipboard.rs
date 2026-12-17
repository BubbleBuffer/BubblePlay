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

use self::newest::Newest;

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
    /// The PNG last written to this computer's clipboard, for Ctrl+V to tell the PC's own image
    /// from one copied here.
    latest_png: Option<Vec<u8>>,
    /// Counts what was received, so a write that finishes late cannot clear a newer copy.
    version: u64,
    wake: Option<Wake>,
    /// Which copy, here or on the PC, was made last.
    newest: Newest,
}

impl Default for State {
    fn default() -> Self {
        Self {
            capable: false,
            secure: false,
            auto_copy: true,
            receiver: Reassembly::default(),
            pending: None,
            latest_png: None,
            version: 0,
            wake: None,
            newest: Newest::default(),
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

    /// `png` is the image the PC sent last, already on this clipboard and not replaced by a newer
    /// copy waiting: Ctrl+V should paste the PC's own clipboard instead of sending it back.
    pub fn is_pcs_image(&self, png: &[u8]) -> bool {
        let state = self.state();
        state.pending.is_none() && state.latest_png.as_deref() == Some(png)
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
            state.newest = Newest::default();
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
                    state.newest.content_seen(os::sequence());
                    (true, true)
                }
                None => (false, false),
            }
        });
        if received && self.state().auto_copy {
            self.write_if_in_front();
        }
    }

    /// `input-capabilities`: the host announces its copies, and takes the fresh flag on text.
    pub(crate) fn set_copy_flags(&self, notice: bool, recency: bool) {
        let mut state = self.state();
        state.newest.notice = notice;
        state.newest.recency = recency;
    }

    /// `clipboard-copied`: the PC has a copy newer than this computer's clipboard.
    pub(crate) fn pc_copied(&self) {
        self.state().newest.pc_copied(os::sequence());
    }

    /// A clipboard file offer: the same for a host that sends no notices.
    pub(crate) fn pc_offered(&self) {
        self.state().newest.content_seen(os::sequence());
    }

    /// A plain Ctrl+C or Ctrl+X went to the PC.
    pub fn copy_sent(&self) {
        self.state()
            .newest
            .copy_sent(std::time::Instant::now(), os::sequence());
    }

    /// Whether this computer's clipboard was copied after the PC's last copy (Ctrl+V pastes it).
    pub fn local_is_newest(&self) -> bool {
        self.state()
            .newest
            .local_is_newest(std::time::Instant::now(), os::sequence())
    }

    /// Local text may go to the PC with Ctrl+V: whether the fresh flag goes with it, or None when
    /// the host takes no clipboard now.
    pub fn text_paste_flags(&self) -> Option<bool> {
        let state = self.state();
        (state.capable && !state.secure).then_some(state.newest.recency)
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
                state.newest.pc_copied(os::sequence());
                state.latest_png = match state.pending.take() {
                    Some(Content::Png(data)) => Some(data),
                    _ => None,
                };
            }
            (done, done)
        })
    }
}

fn clear(state: &mut State) {
    state.pending = None;
    state.latest_png = None;
    state.version += 1;
    state.receiver.reset();
}

#[cfg(windows)]
#[path = "clipboard/os_windows.rs"]
mod os;
#[cfg(not(windows))]
#[path = "clipboard/os_other.rs"]
mod os;

mod newest;

#[cfg(test)]
#[path = "clipboard/tests.rs"]
mod tests;
