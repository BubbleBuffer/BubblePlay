//! Text on this computer's clipboard for Ctrl+V: sent to the PC as clipboard packets (type 12)
//! with the paste flag, the way the web viewer sends it, so the PC puts it on its clipboard and
//! pastes it. Limits as the host's: chunks of 8192 bytes, at most 128 of them, 1 MiB in all.
//! Clipboard text is never logged.

use std::sync::atomic::{AtomicU16, Ordering};

use windows::Win32::System::Ole::CF_UNICODETEXT;

use super::paste_image::read;
use crate::input::protocol::{
    clipboard_chunk_flags, CLIPBOARD_CHUNK_BYTES, CLIPBOARD_FLAG_FRESH, CLIPBOARD_FLAG_PASTE,
    CLIPBOARD_MAX_CHUNKS,
};
use crate::net::InputLink;

const MAX_BYTES: usize = 1024 * 1024;

/// The clipboard's text, if it holds some.
pub fn clipboard_text() -> Option<String> {
    let bytes = read(CF_UNICODETEXT.0 as u32)?;
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0)
        .collect();
    (!units.is_empty()).then(|| String::from_utf16_lossy(&units))
}

/// The packets that carry `text`, split on character boundaries; None for empty text or text over
/// the limits. `fresh` marks it newer than the PC's own last copy.
pub fn text_packets(id: u16, text: &str, fresh: bool) -> Option<Vec<Vec<u8>>> {
    if text.is_empty() || text.len() > MAX_BYTES {
        return None;
    }
    let mut parts = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut end = rest.len().min(CLIPBOARD_CHUNK_BYTES);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (part, tail) = rest.split_at(end);
        parts.push(part);
        rest = tail;
    }
    if parts.len() > usize::from(CLIPBOARD_MAX_CHUNKS) {
        return None;
    }
    let flags = CLIPBOARD_FLAG_PASTE | if fresh { CLIPBOARD_FLAG_FRESH } else { 0 };
    let count = parts.len() as u16;
    Some(
        parts
            .iter()
            .enumerate()
            .map(|(index, part)| {
                clipboard_chunk_flags(id, index as u16, count, part.as_bytes(), flags)
            })
            .collect(),
    )
}

/// Sends the text to the PC; false when it could not go (the key then goes to the PC instead).
pub fn send_text(link: &InputLink, text: &str, fresh: bool) -> bool {
    static NEXT_ID: AtomicU16 = AtomicU16::new(1);
    let Some(packets) = text_packets(NEXT_ID.fetch_add(1, Ordering::Relaxed), text, fresh) else {
        return false;
    };
    let epoch = link.snapshot().epoch;
    let mut packets = packets.into_iter();
    // Once the first chunk is in, the rest follow; a refused first chunk sends nothing.
    packets.next().is_some_and(|first| link.send(epoch, first)) && {
        for packet in packets {
            link.send(epoch, packet);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_goes_as_paste_chunks_on_character_boundaries_within_the_limits() {
        let packets = text_packets(7, "hé", true).unwrap();
        assert_eq!(
            packets,
            vec![[&[12, 3, 7, 0, 0, 0, 1, 0][..], "hé".as_bytes()].concat()]
        );
        assert_eq!(text_packets(7, "x", false).unwrap()[0][1], 1);
        // A two-byte character at the chunk edge moves whole to the next chunk.
        let text = format!("{}é", "a".repeat(CLIPBOARD_CHUNK_BYTES - 1));
        let packets = text_packets(1, &text, false).unwrap();
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0].len(), 8 + CLIPBOARD_CHUNK_BYTES - 1);
        assert_eq!(&packets[1][8..], "é".as_bytes());
        assert!(text_packets(1, "", false).is_none());
        assert!(text_packets(1, &"a".repeat(MAX_BYTES), false).is_some());
        assert!(text_packets(1, &"a".repeat(MAX_BYTES + 1), false).is_none());
    }
}
