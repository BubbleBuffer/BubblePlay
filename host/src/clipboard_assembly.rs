//! Browser -> host clipboard text packets (type 12): decoding and reassembly.
//!
//! Flags: `1` paste, `2` the sender says this text is a fresh copy, `4` it says
//! the text is one it already had. Neither fresh nor stale bit means the sender
//! predates the freshness bits ([`crate::clipboard_recency`]).

use crate::clipboard_recency::Freshness;
use crate::input::{CLIPBOARD_CHUNK_BYTES, CLIPBOARD_MAX_CHUNKS};

const FLAG_PASTE: u8 = 1;
const KNOWN_FLAGS: u8 =
    FLAG_PASTE | crate::clipboard_recency::FLAG_FRESH | crate::clipboard_recency::FLAG_STALE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClipboardChunk {
    pub(crate) paste: bool,
    pub(crate) freshness: Freshness,
    pub(crate) id: u16,
    pub(crate) index: u16,
    pub(crate) count: u16,
    pub(crate) bytes: Vec<u8>,
}

impl ClipboardChunk {
    pub(crate) fn decode(data: &[u8]) -> Option<Self> {
        if !(8..=8 + CLIPBOARD_CHUNK_BYTES).contains(&data.len()) {
            return None;
        }
        let flags = data[1];
        let id = u16::from_le_bytes([data[2], data[3]]);
        let index = u16::from_le_bytes([data[4], data[5]]);
        let count = u16::from_le_bytes([data[6], data[7]]);
        if flags & !KNOWN_FLAGS != 0 || count == 0 || count > CLIPBOARD_MAX_CHUNKS || index >= count
        {
            return None;
        }
        Some(Self {
            paste: flags & FLAG_PASTE != 0,
            freshness: Freshness::from_flags(flags),
            id,
            index,
            count,
            bytes: data[8..].to_vec(),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ClipboardProgress {
    Pending,
    Complete {
        text: String,
        paste: bool,
        freshness: Freshness,
    },
    Rejected,
}

/// Reassembles chunked browser clipboard text. Chunks arrive in order on a
/// reliable channel; anything else discards the transfer.
#[derive(Debug, Default)]
pub(crate) struct ClipboardAssembly {
    pub(crate) active: bool,
    pub(crate) id: u16,
    pub(crate) next: u16,
    pub(crate) count: u16,
    pub(crate) paste: bool,
    pub(crate) freshness: Freshness,
    pub(crate) bytes: Vec<u8>,
}

impl ClipboardAssembly {
    pub(crate) fn push(&mut self, chunk: ClipboardChunk) -> ClipboardProgress {
        if chunk.index == 0 {
            self.active = true;
            self.id = chunk.id;
            self.count = chunk.count;
            self.paste = chunk.paste;
            self.freshness = chunk.freshness;
            self.next = 0;
            self.bytes.clear();
        } else if !self.active
            || chunk.id != self.id
            || chunk.count != self.count
            || chunk.index != self.next
            || chunk.paste != self.paste
            || chunk.freshness != self.freshness
        {
            self.reset();
            return ClipboardProgress::Rejected;
        }
        if self.bytes.len() + chunk.bytes.len() > crate::clipboard::MAX_CLIPBOARD_BYTES {
            self.reset();
            return ClipboardProgress::Rejected;
        }
        self.bytes.extend_from_slice(&chunk.bytes);
        self.next += 1;
        if self.next < self.count {
            return ClipboardProgress::Pending;
        }
        let bytes = std::mem::take(&mut self.bytes);
        let (paste, freshness) = (self.paste, self.freshness);
        self.reset();
        match String::from_utf8(bytes) {
            Ok(text) if !text.is_empty() => ClipboardProgress::Complete {
                text,
                paste,
                freshness,
            },
            _ => ClipboardProgress::Rejected,
        }
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: u16, index: u16, count: u16, bytes: &[u8]) -> ClipboardChunk {
        ClipboardChunk {
            paste: true,
            freshness: Freshness::Unknown,
            id,
            index,
            count,
            bytes: bytes.to_vec(),
        }
    }

    #[test]
    fn clipboard_assembly_requires_ordered_complete_utf8() {
        let mut assembly = ClipboardAssembly::default();
        assert_eq!(
            assembly.push(chunk(1, 0, 2, &[0xC3])),
            ClipboardProgress::Pending
        );
        assert_eq!(
            assembly.push(chunk(1, 1, 2, &[0xA9])),
            ClipboardProgress::Complete {
                text: "é".into(),
                paste: true,
                freshness: Freshness::Unknown
            }
        );
        assert_eq!(
            assembly.push(chunk(2, 1, 2, b"x")),
            ClipboardProgress::Rejected
        );
        assert_eq!(
            assembly.push(chunk(3, 0, 3, b"a")),
            ClipboardProgress::Pending
        );
        assert_eq!(
            assembly.push(chunk(3, 2, 3, b"c")),
            ClipboardProgress::Rejected
        );
        assert_eq!(
            assembly.push(chunk(4, 0, 1, &[0xFF])),
            ClipboardProgress::Rejected
        );
        assert_eq!(
            assembly.push(chunk(5, 0, 1, b"")),
            ClipboardProgress::Rejected
        );
        // A new transfer restarts cleanly after an abandoned one.
        assembly.push(chunk(6, 0, 2, b"a"));
        assert_eq!(
            assembly.push(chunk(7, 0, 1, b"b")),
            ClipboardProgress::Complete {
                text: "b".into(),
                paste: true,
                freshness: Freshness::Unknown
            }
        );
    }

    #[test]
    fn clipboard_assembly_rejects_more_than_one_mebibyte() {
        let mut assembly = ClipboardAssembly::default();
        let full = vec![b'x'; CLIPBOARD_CHUNK_BYTES];
        for index in 0..CLIPBOARD_MAX_CHUNKS - 1 {
            assert_eq!(
                assembly.push(chunk(1, index, CLIPBOARD_MAX_CHUNKS, &full)),
                ClipboardProgress::Pending
            );
        }
        assert!(matches!(
            assembly.push(chunk(
                1,
                CLIPBOARD_MAX_CHUNKS - 1,
                CLIPBOARD_MAX_CHUNKS,
                &full
            )),
            ClipboardProgress::Complete { .. }
        ));
        let mut over = ClipboardAssembly {
            active: true,
            id: 1,
            next: 1,
            count: 2,
            paste: true,
            bytes: vec![b'x'; crate::clipboard::MAX_CLIPBOARD_BYTES],
            ..ClipboardAssembly::default()
        };
        assert_eq!(over.push(chunk(1, 1, 2, b"y")), ClipboardProgress::Rejected);
    }
}
