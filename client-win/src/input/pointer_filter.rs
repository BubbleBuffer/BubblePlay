//! Mouse moves that carry nothing new. Windows sends a `WM_MOUSEMOVE` at the old screen position
//! when the picture moves under a resting pointer; mapped through the moved picture it would send
//! the PC's cursor somewhere the user never pointed, between the two clicks of a double-click.
//! A press in the place of the last one, in double-click time, goes to the PC at that press's
//! point even when the view has panned since (a late cursor sample can do that).

use windows::Win32::UI::{
    Input::KeyboardAndMouse::GetDoubleClickTime,
    WindowsAndMessaging::{GetMessageTime, GetSystemMetrics, SM_CXDOUBLECLK},
};

/// Where a press was (client pixels), the point sent for it, and when (ms).
type Press = ((f64, f64), (u16, u16), u32);

#[derive(Default)]
pub(super) struct PointerFilter {
    /// The last pointer position the input saw (a move or a button), in client pixels.
    last: Option<(f64, f64)>,
    /// The picture's size: it changes with the zoom and the window, not when the view pans.
    size: Option<(f64, f64)>,
    /// The last press.
    press: Option<Press>,
}

impl PointerFilter {
    /// Whether a move to `(x, y)` is a real move. The first one after a reset always is.
    pub(super) fn moved(&mut self, x: f64, y: f64) -> bool {
        let same = self.last == Some((x, y));
        self.last = Some((x, y));
        !same
    }

    /// A button went down or up at `(x, y)`, which the view maps to `host`: a move there
    /// afterwards is not new. Returns the point to send: a press in the place of the last one,
    /// in double-click time, and the release in the place of the last press, keep that press's
    /// point.
    pub(super) fn press(&mut self, x: f64, y: f64, down: bool, host: (u16, u16)) -> (u16, u16) {
        // SAFETY: plain system queries.
        let (now, window, slop) = unsafe {
            (
                GetMessageTime() as u32,
                GetDoubleClickTime(),
                f64::from(GetSystemMetrics(SM_CXDOUBLECLK)) / 2.0,
            )
        };
        self.press_at((x, y), down, host, now, window, slop)
    }

    fn press_at(
        &mut self,
        (x, y): (f64, f64),
        down: bool,
        host: (u16, u16),
        now: u32,
        window: u32,
        slop: f64,
    ) -> (u16, u16) {
        self.last = Some((x, y));
        let near = |at: (f64, f64)| (at.0 - x).abs() <= slop && (at.1 - y).abs() <= slop;
        match self.press {
            Some((at, point, t)) if near(at) && (!down || now.wrapping_sub(t) <= window) => {
                if down {
                    self.press = Some((at, point, now));
                }
                point
            }
            _ if down => {
                self.press = Some(((x, y), host, now));
                host
            }
            _ => host,
        }
    }

    /// The picture's current size. A zoom or a resize re-maps the pointer on purpose, so the
    /// next move goes out even from the same position; a pan does not.
    pub(super) fn picture(&mut self, size: Option<(f64, f64)>) {
        if self.size != size {
            self.size = size;
            self.last = None;
            self.press = None;
        }
    }

    /// Focus came or went, or input was released: the next move goes out.
    pub(super) fn reset(&mut self) {
        self.last = None;
        self.press = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_to_the_resting_position_is_dropped_but_a_real_move_and_a_new_zoom_still_go_out() {
        let mut filter = PointerFilter::default();
        filter.picture(Some((1000.0, 600.0)));
        assert!(filter.moved(10.0, 20.0), "the first move goes out");
        assert!(
            !filter.moved(10.0, 20.0),
            "the same position again is the platform's"
        );
        filter.press_at((30.0, 40.0), true, (1, 1), 0, 500, 2.0);
        assert!(
            !filter.moved(30.0, 40.0),
            "the move that follows a click in place"
        );
        assert!(filter.moved(31.0, 40.0), "a real move after it goes out");
        filter.picture(Some((1000.0, 600.0)));
        assert!(
            !filter.moved(31.0, 40.0),
            "a pan changes only the offset, not the size"
        );
        filter.picture(Some((4000.0, 2400.0)));
        assert!(
            filter.moved(31.0, 40.0),
            "the first move after a zoom or resize goes out"
        );
        filter.reset();
        assert!(
            filter.moved(31.0, 40.0),
            "the first move after a focus change goes out"
        );
    }

    #[test]
    fn a_press_in_the_place_of_the_last_one_keeps_its_point_when_the_view_panned_between() {
        let mut filter = PointerFilter::default();
        let (window, slop) = (500, 2.0);
        let at = |f: &mut PointerFilter, x, down, host, now| {
            f.press_at((x, 50.0), down, host, now, window, slop)
        };
        assert_eq!(at(&mut filter, 100.0, true, (500, 300), 0), (500, 300));
        assert_eq!(at(&mut filter, 100.0, false, (500, 300), 40), (500, 300));
        // The view panned: the same client position now maps elsewhere.
        assert_eq!(at(&mut filter, 100.0, true, (530, 330), 150), (500, 300));
        assert_eq!(at(&mut filter, 100.0, false, (530, 330), 190), (500, 300));
        assert_eq!(
            at(&mut filter, 101.0, true, (532, 330), 300),
            (500, 300),
            "within the slop"
        );
        // Another place, or too late, is a new click, and a release elsewhere is a drag's.
        assert_eq!(at(&mut filter, 140.0, true, (600, 330), 350), (600, 330));
        assert_eq!(at(&mut filter, 100.0, true, (530, 330), 900), (530, 330));
        assert_eq!(at(&mut filter, 160.0, false, (700, 400), 950), (700, 400));
    }
}
