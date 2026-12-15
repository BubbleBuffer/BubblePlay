//! A native file drop waiting in the main loop for its files, and the input that ends it.

use std::time::Instant;
use tracing::info;
use windows::Win32::Foundation::POINT;

pub(crate) struct PendingNativeDrop {
    pub request: bubbleplay_host::native_file_drop::NativeDropRequest,
    pub since: Instant,
    pub target: Option<bubbleplay_host::native_file_drop::NativeDropTarget>,
    pub input: Option<bubbleplay_host::native_file_drop::NativeDropInputGuard>,
    /// Where the drop lands on the desktop, fixed when it was offered.
    pub point: POINT,
    /// The monitor the point was mapped on; leaving it ends the drop.
    pub region: bubbleplay_host::input::DesktopRegion,
}
impl PendingNativeDrop {
    pub(crate) fn note_input(&mut self, data: &[u8]) -> bool {
        if self.target.is_none() {
            return false;
        }
        prepared_drop_input_invalidates(data)
    }
}
pub(crate) fn prepared_drop_input_invalidates(data: &[u8]) -> bool {
    match data.first().copied() {
        Some(0) => data.len() == 3, // key press
        Some(4) => data.len() == 2 && data[1] != 0,
        Some(5) => data.len() == 3 && (data[1] != 0 || data[2] != 0),
        Some(7) => data.len() == 11 && data[7..11].iter().any(|value| *value != 0),
        Some(9) => data.len() == 8 && data[7] != 0,
        Some(11) => data.len() > 1,
        Some(12) => data.len() >= 8 && data[1] & 1 != 0, // paste, not clipboard synchronization
        Some(13) => data.len() == 6 && data[1] & 1 == 0,
        _ => false, // motion, releases and cursor feedback cannot change the binding
    }
}
pub(crate) fn invalidate_pending_drop_input(pending: &mut Option<PendingNativeDrop>, data: &[u8]) {
    if pending
        .as_mut()
        .is_some_and(|pending| pending.note_input(data))
    {
        pending.take().unwrap().request.reject("drop-interrupted");
        info!(
            reason = "drop-interrupted",
            "prepared native file drop cancelled"
        );
    }
}
