//! An image on this computer's clipboard as PNG bytes for Ctrl+V: the registered "PNG" format
//! as it is, or a device-independent bitmap (CF_DIB, what Print Screen leaves) turned into a PNG.
//! The PNG is written with stored (uncompressed) blocks: no codec, any pixel.

use windows::core::w;
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_DIB;

/// What the clipboard holds as an image.
pub enum ClipboardImage {
    /// A PNG, ready to send.
    Png(Vec<u8>),
    /// A packed bitmap: `BITMAPINFOHEADER` (or later) and the pixels.
    Dib(Vec<u8>),
}

impl ClipboardImage {
    /// The PNG to send; None when a bitmap is of a kind that is not read.
    pub fn into_png(self) -> Option<Vec<u8>> {
        match self {
            Self::Png(png) => Some(png),
            Self::Dib(dib) => png_from_dib(&dib),
        }
    }
}

fn png_format() -> u32 {
    // SAFETY: only registers (or finds) a name.
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

/// Whether the clipboard holds an image, without reading it.
pub fn clipboard_has_image() -> bool {
    let png = png_format();
    // SAFETY: only asks.
    unsafe {
        (png != 0 && IsClipboardFormatAvailable(png).is_ok())
            || IsClipboardFormatAvailable(u32::from(CF_DIB.0)).is_ok()
    }
}

/// The clipboard's image: a PNG when it has one, else its bitmap.
pub fn clipboard_image() -> Option<ClipboardImage> {
    let png = png_format();
    if png != 0 {
        if let Some(bytes) = read(png) {
            return Some(ClipboardImage::Png(bytes));
        }
    }
    read(u32::from(CF_DIB.0)).map(ClipboardImage::Dib)
}

/// A copy of one clipboard format's memory.
pub(super) fn read(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open for the read and closed again; the memory belongs to it and
    // is locked only while it is copied.
    unsafe {
        if IsClipboardFormatAvailable(format).is_err() || OpenClipboard(None).is_err() {
            return None;
        }
        let bytes = match GetClipboardData(format) {
            Ok(HANDLE(memory)) if !memory.is_null() => {
                let memory = HGLOBAL(memory);
                let size = GlobalSize(memory);
                let start = GlobalLock(memory).cast::<u8>();
                if start.is_null() {
                    None
                } else {
                    let copy = std::slice::from_raw_parts(start, size).to_vec();
                    let _unlocked = GlobalUnlock(memory);
                    Some(copy)
                }
            }
            _ => None,
        };
        let _closed = CloseClipboard();
        bytes
    }
}

fn le16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn le32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// A 24 or 32 bit uncompressed bitmap (the colors in the usual order) as a PNG; None for any
/// other kind.
pub fn png_from_dib(dib: &[u8]) -> Option<Vec<u8>> {
    const BI_RGB: u32 = 0;
    const BI_BITFIELDS: u32 = 3;
    let header = le32(dib, 0)? as usize;
    let (width, height) = (le32(dib, 4)? as i32, le32(dib, 8)? as i32);
    let (bits, compression) = (usize::from(le16(dib, 14)?), le32(dib, 16)?);
    if !matches!(header, 40 | 108 | 124) || width <= 0 || height == 0 || !matches!(bits, 24 | 32) {
        return None;
    }
    let mut start = header;
    match compression {
        BI_RGB => {}
        BI_BITFIELDS if bits == 32 => {
            let masks = [le32(dib, 40)?, le32(dib, 44)?, le32(dib, 48)?];
            if masks != [0x00FF_0000, 0x0000_FF00, 0x0000_00FF] {
                return None;
            }
            start += if header == 40 { 12 } else { 0 };
        }
        _ => return None,
    }
    start = start.checked_add(le32(dib, 32)? as usize * 4)?;
    let (width, rows) = (width as usize, height.unsigned_abs() as usize);
    let stride = (width * bits).div_ceil(32) * 4;
    let pixels = dib.get(start..start.checked_add(stride.checked_mul(rows)?)?)?;
    let step = bits / 8;
    let mut rgb = Vec::with_capacity(width * rows * 3);
    for y in 0..rows {
        let from = if height > 0 { rows - 1 - y } else { y };
        for pixel in pixels[from * stride..][..width * step].chunks_exact(step) {
            rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
        }
    }
    Some(encode_rgb(width as u32, rows as u32, &rgb))
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (n, slot) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *slot = c;
    }
    !data
        .iter()
        .fold(!0u32, |c, byte| table[((c ^ u32::from(*byte)) & 255) as usize] ^ (c >> 8))
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// A zlib stream of stored blocks.
fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = if raw.is_empty() { vec![raw] } else { raw.chunks(65_535).collect() };
    for (index, block) in blocks.iter().enumerate() {
        out.push(u8::from(index + 1 == blocks.len()));
        out.extend_from_slice(&(block.len() as u16).to_le_bytes());
        out.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        out.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in raw {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

/// An 8-bit RGB PNG of `rgb` (rows of `3 * width` bytes, no padding).
pub fn encode_rgb(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let row = width as usize * 3;
    let mut raw = Vec::with_capacity(rgb.len() + height as usize);
    for line in rgb.chunks_exact(row.max(1)) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bottom-up 24 bit bitmap of 2 x 2 pixels: red, green / blue, white (rows padded to 8).
    fn dib() -> Vec<u8> {
        let mut dib = Vec::new();
        for field in [40u32, 2, 2] {
            dib.extend_from_slice(&field.to_le_bytes());
        }
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&24u16.to_le_bytes());
        dib.extend_from_slice(&[0; 24]);
        dib.extend_from_slice(&[255, 0, 0, 255, 255, 255, 0, 0]); // blue, white (bottom row)
        dib.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]); // red, green (top row)
        dib
    }

    /// The pixels back out of a PNG made of stored blocks.
    fn unpacked(png: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let mut at = 8;
        let (mut header, mut data) = (Vec::new(), Vec::new());
        while at < png.len() {
            let length = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
            let kind = &png[at + 4..at + 8];
            let body = &png[at + 8..at + 8 + length];
            let crc = u32::from_be_bytes(png[at + 8 + length..at + 12 + length].try_into().unwrap());
            assert_eq!(crc, crc32(&png[at + 4..at + 8 + length]), "crc of {kind:?}");
            match kind {
                b"IHDR" => header = body.to_vec(),
                b"IDAT" => data = body.to_vec(),
                _ => {}
            }
            at += 12 + length;
        }
        let (mut raw, mut at) = (Vec::new(), 2);
        loop {
            let last = data[at] == 1;
            let length = u16::from_le_bytes([data[at + 1], data[at + 2]]) as usize;
            raw.extend_from_slice(&data[at + 5..at + 5 + length]);
            at += 5 + length;
            if last {
                return (header, raw);
            }
        }
    }

    #[test]
    fn a_screenshot_bitmap_becomes_a_png_with_the_same_pixels_the_right_way_up() {
        let png = png_from_dib(&dib()).expect("a 24 bit bitmap is read");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        let (header, raw) = unpacked(&png);
        assert_eq!(&header[..8], &[0, 0, 0, 2, 0, 0, 0, 2]);
        // Each row: filter byte 0, then RGB. The bitmap's last row is the picture's top.
        assert_eq!(raw, [0, 255, 0, 0, 0, 255, 0, 0, 0, 0, 255, 255, 255, 255]);
        // A kind that is not read is not taken.
        let mut indexed = dib();
        indexed[14] = 8;
        assert!(png_from_dib(&indexed).is_none());
    }
}
