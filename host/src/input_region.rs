//! The input sink maps a click by the size of the desktop the frames show. The desktop can change size
//! under a running host (a game, the user, a monitor), and the capture follows it lazily, so the sink
//! takes the size of every frame instead of the one it read when the host started.
use super::{refresh_input_geometry, CursorTracker, DesktopRegion, InputSink};
use std::time::Instant;

/// Called with the region of each captured frame; `recovered` is a capture that was just recreated.
pub(super) fn follow(
    input: &mut InputSink,
    cursor: &mut CursorTracker,
    region: DesktopRegion,
    recovered: bool,
) {
    if recovered || region != input.absolute_region() {
        refresh_input_geometry(input, cursor, region, Instant::now());
    }
}
