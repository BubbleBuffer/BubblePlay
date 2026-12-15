//! Where a frame lands in the viewport.

use crate::surface::Rect;
use windows::Win32::Foundation::RECT;

/// Largest centred rectangle with the frame's aspect ratio inside `viewport`.
pub(super) fn letterbox(width: u32, height: u32, viewport: Rect) -> RECT {
    let (fw, fh) = (width as f32, height as f32);
    let scale = (viewport.w / fw).min(viewport.h / fh).max(0.0);
    let (dw, dh) = ((fw * scale).round(), (fh * scale).round());
    let left = viewport.x + ((viewport.w - dw) / 2.0).floor();
    let top = viewport.y + ((viewport.h - dh) / 2.0).floor();
    RECT {
        left: left as i32,
        top: top as i32,
        right: (left + dw) as i32,
        bottom: (top + dh) as i32,
    }
}

pub(super) fn viewport_rect(viewport: Rect) -> RECT {
    RECT {
        left: viewport.x.floor() as i32,
        top: viewport.y.floor() as i32,
        right: (viewport.x + viewport.w).ceil() as i32,
        bottom: (viewport.y + viewport.h).ceil() as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterbox_fits_and_centres() {
        let v = Rect {
            x: 10.0,
            y: 20.0,
            w: 1000.0,
            h: 1000.0,
        };
        // 2:1 source into a square viewport: full width, centred vertically.
        let r = letterbox(2000, 1000, v);
        assert_eq!((r.left, r.right), (10, 1010));
        assert_eq!((r.top, r.bottom), (20 + 250, 20 + 250 + 500));
        // Taller source: full height, centred horizontally.
        let r = letterbox(1000, 2000, v);
        assert_eq!((r.top, r.bottom), (20, 1020));
        assert_eq!((r.left, r.right), (10 + 250, 10 + 250 + 500));
    }
}
