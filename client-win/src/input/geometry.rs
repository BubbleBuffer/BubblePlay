//! Window and picture geometry for the capture, in physical client pixels.
use super::protocol;
use crate::surface::Rect;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT},
    Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    },
    UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect},
};

/// Whether the window covers the whole monitor it is on: the session's Fullscreen.
pub(super) fn fills_monitor(hwnd: HWND) -> bool {
    let mut window = windows::Win32::Foundation::RECT::default();
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetWindowRect(hwnd, &mut window).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                .as_bool()
            && window.left <= info.rcMonitor.left
            && window.top <= info.rcMonitor.top
            && window.right >= info.rcMonitor.right
            && window.bottom >= info.rcMonitor.bottom
    }
}
pub(super) fn client_point(lp: LPARAM) -> (f64, f64) {
    (
        (lp.0 & 65535) as i16 as f64,
        ((lp.0 >> 16) & 65535) as i16 as f64,
    )
}
/// A mouse message's screen position (wheel messages carry one) in client pixels.
pub(super) fn screen_to_client(hwnd: HWND, lp: LPARAM) -> (f64, f64) {
    let mut point = POINT {
        x: (lp.0 & 65535) as i16 as i32,
        y: ((lp.0 >> 16) & 65535) as i16 as i32,
    };
    // A failed conversion leaves the screen position, which maps nowhere in the window: no effect.
    unsafe { ScreenToClient(hwnd, &mut point) }.as_bool();
    (point.x as f64, point.y as f64)
}
pub(crate) fn inside(rect: Rect, x: f64, y: f64) -> bool {
    x >= rect.x as f64
        && y >= rect.y as f64
        && x <= (rect.x + rect.w) as f64
        && y <= (rect.y + rect.h) as f64
}
/// Whether a point lies on the session chrome, which belongs to the app and never to the remote
/// PC: the chrome is drawn over the video in the same window, and clicks there stay local.
pub(crate) fn on_chrome(chrome: &[Rect], x: f64, y: f64) -> bool {
    chrome.iter().any(|rect| inside(*rect, x, y))
}
/// Whether the cursor is over the session chrome now (client pixels of `hwnd`).
pub(super) fn cursor_on_chrome(chrome: &[Rect], hwnd: HWND) -> bool {
    let mut point = POINT::default();
    unsafe {
        if chrome.is_empty() || GetCursorPos(&mut point).is_err() {
            return false;
        }
        if !ScreenToClient(hwnd, &mut point).as_bool() {
            return false;
        }
    }
    on_chrome(chrome, point.x as f64, point.y as f64)
}
/// Matches the media renderer's integer blit rect, including pixel rounding.
pub(crate) fn video_content(rect: Rect, width: u32, height: u32) -> Option<protocol::Rect> {
    if width == 0
        || height == 0
        || ![rect.x, rect.y, rect.w, rect.h]
            .iter()
            .all(|v| v.is_finite())
        || rect.w <= 0.0
        || rect.h <= 0.0
    {
        return None;
    }
    let scale = (rect.w / width as f32).min(rect.h / height as f32);
    let (w, h) = (
        (width as f32 * scale).round(),
        (height as f32 * scale).round(),
    );
    Some(protocol::Rect {
        x: (rect.x + ((rect.w - w) / 2.0).floor()) as i32 as f64,
        y: (rect.y + ((rect.h - h) / 2.0).floor()) as i32 as f64,
        w: w as f64,
        h: h as f64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chrome_rectangles_take_the_points_over_the_video() {
        let bar = Rect {
            x: 100.0,
            y: 0.0,
            w: 200.0,
            h: 40.0,
        };
        assert!(on_chrome(&[bar], 150.0, 20.0));
        assert!(!on_chrome(&[bar], 150.0, 60.0));
        assert!(!on_chrome(&[], 150.0, 20.0));
    }
    #[test]
    fn integer_letterbox_matches_video_blit_and_maps_bars_at_edges() {
        let r = video_content(
            Rect {
                x: 10.0,
                y: 20.0,
                w: 801.0,
                h: 601.0,
            },
            1920,
            1080,
        )
        .unwrap();
        assert_eq!(
            r,
            protocol::Rect {
                x: 10.0,
                y: 95.0,
                w: 801.0,
                h: 451.0
            }
        );
        assert_eq!(protocol::absolute_point(r, r.x, r.y), Some((0, 0)));
        assert_eq!(
            protocol::absolute_point(r, r.x + r.w, r.y + r.h),
            Some((65535, 65535))
        );
        assert!(video_content(Rect::default(), 1920, 1080).is_none());
    }
}
