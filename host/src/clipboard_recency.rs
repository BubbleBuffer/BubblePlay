//! The most recent copy wins between the host clipboard and a client's text.
//!
//! The host records every change it did not make itself (any format, even one
//! that is never synced) as a local copy. Client text is applied only when it
//! comes from a client-side copy newer than that. Order is decided by events on
//! the host, never by comparing the clocks of two machines.
//!
//! The sender states freshness in the clipboard packet flags: `fresh` (a copy
//! it just made), `stale` (text it already had: a repeat, an echo of host text)
//! or nothing (an older client).

use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::System::DataExchange::{
    CountClipboardFormats, IsClipboardFormatAvailable, RegisterClipboardFormatW,
};

pub(crate) const FLAG_FRESH: u8 = 2;
pub(crate) const FLAG_STALE: u8 = 4;
const CF_UNICODETEXT: u32 = 13;
const IMAGE_AND_FILE_FORMATS: [u32; 3] = [8, 17, 15]; // CF_DIB, CF_DIBV5, CF_HDROP

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Freshness {
    /// An older client that does not say.
    #[default]
    Unknown,
    Fresh,
    Stale,
}

impl Freshness {
    pub(crate) fn from_flags(flags: u8) -> Self {
        match (flags & FLAG_FRESH != 0, flags & FLAG_STALE != 0) {
            (true, false) => Self::Fresh,
            (false, true) => Self::Stale,
            _ => Self::Unknown,
        }
    }
}

/// What the host's latest local copy was, if there is one newer than the last
/// client text applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LocalCopy {
    #[default]
    None,
    Text,
    /// An image, files or anything else that is not plain text.
    Other,
}

#[derive(Debug, Default)]
pub struct Recency {
    local: LocalCopy,
}

impl Recency {
    pub fn note_local_copy(&mut self, kind: LocalCopy) {
        if kind != LocalCopy::None {
            self.local = kind;
        }
    }

    /// The client text just written is now the newest copy.
    pub fn note_client_write(&mut self) {
        self.local = LocalCopy::None;
    }

    /// Whether client text may replace the host clipboard now.
    pub fn accepts(&self, freshness: Freshness) -> bool {
        match freshness {
            Freshness::Fresh => true,
            Freshness::Stale => self.local == LocalCopy::None,
            // Legacy behaviour (client text wins) except over an image or files.
            Freshness::Unknown => self.local != LocalCopy::Other,
        }
    }

    /// A change the poll has not reported yet (`current` differs from the last
    /// sequence it saw) is a local copy that happened before this text arrived.
    pub fn observe_unseen(
        &mut self,
        known: Option<u32>,
        current: u32,
        kind: impl FnOnce() -> LocalCopy,
    ) {
        if current != 0 && known.is_some_and(|known| known != current) && !is_own_write(current) {
            self.note_local_copy(kind());
        }
    }
}

static LAST_OWN_SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// Record a clipboard write made by this host (client text, a file list) and
/// return its sequence number, so the poll never counts it as a local copy.
pub fn own_write(sequence: u32) -> u32 {
    LAST_OWN_SEQUENCE.store(sequence, Ordering::Release);
    sequence
}

pub fn is_own_write(sequence: u32) -> bool {
    sequence != 0 && LAST_OWN_SEQUENCE.load(Ordering::Acquire) == sequence
}

/// The kind of content the clipboard holds, `None` when it holds nothing (an empty clipboard is
/// not a copy).
pub fn clipboard_copy_kind() -> LocalCopy {
    if unsafe { CountClipboardFormats() } == 0 {
        LocalCopy::None
    } else {
        current_copy_kind()
    }
}

/// The kind of content the clipboard holds now (no clipboard open needed).
pub fn current_copy_kind() -> LocalCopy {
    let available =
        |format: u32| format != 0 && unsafe { IsClipboardFormatAvailable(format) }.is_ok();
    let png = unsafe { RegisterClipboardFormatW(windows::core::w!("PNG")) };
    if available(png) || IMAGE_AND_FILE_FORMATS.into_iter().any(available) {
        LocalCopy::Other
    } else if available(CF_UNICODETEXT) {
        LocalCopy::Text
    } else {
        LocalCopy::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_copy_wins_between_host_and_client() {
        use Freshness::{Fresh, Stale, Unknown};
        // (host copies since the last client write, client freshness, applied)
        let table = [
            (LocalCopy::Other, Stale, false), // host image, client resends old text
            (LocalCopy::Other, Unknown, false), // same, older client
            (LocalCopy::Text, Stale, false),  // echo of host text, or a repeat
            (LocalCopy::Other, Fresh, true),  // a genuinely newer client copy
            (LocalCopy::Text, Unknown, true), // older client, text over text
            (LocalCopy::None, Stale, true),   // nothing newer on the host
            (LocalCopy::None, Unknown, true),
        ];
        for (local, freshness, applied) in table {
            let mut recency = Recency::default();
            recency.note_local_copy(local);
            assert_eq!(
                recency.accepts(freshness),
                applied,
                "{local:?} {freshness:?}"
            );
        }
        // Applying client text makes it the newest copy: a later repeat is fine.
        let mut recency = Recency::default();
        recency.note_local_copy(LocalCopy::Other);
        recency.note_client_write();
        assert!(recency.accepts(Stale));

        // The host's own write is not a local copy; a foreign change is, even one
        // the poll has not reported yet.
        let mut recency = Recency::default();
        recency.observe_unseen(Some(0x7fff_0001), own_write(0x7fff_0002), || {
            LocalCopy::Other
        });
        assert!(recency.accepts(Stale), "own write must not count");
        recency.observe_unseen(Some(0x7fff_0002), 0x7fff_0003, || LocalCopy::Other);
        assert!(!recency.accepts(Stale), "an unreported image copy counts");

        // Wire flags: neither bit is an older client; both bits are not trusted.
        assert_eq!(Freshness::from_flags(1), Unknown);
        assert_eq!(Freshness::from_flags(1 | FLAG_FRESH), Fresh);
        assert_eq!(Freshness::from_flags(FLAG_STALE), Stale);
        assert_eq!(Freshness::from_flags(FLAG_FRESH | FLAG_STALE), Unknown);
    }
}
