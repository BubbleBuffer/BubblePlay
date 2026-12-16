//! Mouse moves that carry nothing new. Windows sends a `WM_MOUSEMOVE` at the old screen position
//! when the picture moves under a resting pointer; mapped through the moved picture it would send
//! the PC's cursor somewhere the user never pointed, between the two clicks of a double-click.

#[derive(Default)]
pub(super) struct PointerFilter {
    /// The last pointer position the input saw (a move or a button), in client pixels.
    last: Option<(f64, f64)>,
    /// The picture's size: it changes with the zoom and the window, not when the view pans.
    size: Option<(f64, f64)>,
}

impl PointerFilter {
    /// Whether a move to `(x, y)` is a real move. The first one after a reset always is.
    pub(super) fn moved(&mut self, x: f64, y: f64) -> bool {
        let same = self.last == Some((x, y));
        self.last = Some((x, y));
        !same
    }

    /// A button went down or up at `(x, y)`: a move there afterwards is not new.
    pub(super) fn pressed(&mut self, x: f64, y: f64) {
        self.last = Some((x, y));
    }

    /// The picture's current size. A zoom or a resize re-maps the pointer on purpose, so the
    /// next move goes out even from the same position; a pan does not.
    pub(super) fn picture(&mut self, size: Option<(f64, f64)>) {
        if self.size != size {
            self.size = size;
            self.last = None;
        }
    }

    /// Focus came or went, or input was released: the next move goes out.
    pub(super) fn reset(&mut self) {
        self.last = None;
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
        filter.pressed(30.0, 40.0);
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
}
