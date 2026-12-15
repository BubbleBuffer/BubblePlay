//! The pairing QR code as a module matrix, and how it is laid out in the window.

/// A QR code as a square module matrix.
#[derive(Clone, PartialEq, Eq)]
pub struct QrMatrix {
    pub version: i16,
    pub size: usize,
    dark: Vec<bool>,
}

impl QrMatrix {
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.dark[y * self.size + x]
    }
}

/// Encodes `uri` at error-correction level M. `None` if it does not fit any QR version.
pub fn qr_matrix(uri: &str) -> Option<QrMatrix> {
    use qrcode::{Color, EcLevel, QrCode, Version};
    let code = QrCode::with_error_correction_level(uri.as_bytes(), EcLevel::M).ok()?;
    let version = match code.version() {
        Version::Normal(version) => version,
        Version::Micro(version) => -version,
    };
    let size = code.width();
    let dark = code
        .to_colors()
        .into_iter()
        .map(|color| color == Color::Dark)
        .collect();
    Some(QrMatrix {
        version,
        size,
        dark,
    })
}

/// Pixels per module and the top-left offset that centre a matrix with a 4-module quiet zone in
/// a square box of `box_px`. `None` if even one pixel per module does not fit.
pub fn qr_layout(size: usize, box_px: i32) -> Option<(i32, i32)> {
    let total = i32::try_from(size).ok()?.checked_add(8)?;
    let scale = box_px / total;
    if scale < 1 {
        return None;
    }
    Some((scale, (box_px - scale * size as i32) / 2))
}
