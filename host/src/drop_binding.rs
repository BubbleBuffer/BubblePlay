//! Which media route and viewer epoch a native file drop is tied to.

use crate::file_transfer::DropPoint;

/// The route-specific half of "is a drop allowed now".
#[derive(Debug, PartialEq, Eq)]
pub struct DropMediaBinding<'a> {
    pub ready: bool,
    pub epoch: Option<&'a str>,
}

/// What the main loop knows about the stream. A drop needs the session and the capture; the
/// phases of the media pipeline (input not yet on, first frame, a transition or viewport IDR
/// pending) only matter to the hover preview, which needs a picture to point at.
pub struct StreamPhase {
    pub application_ready: bool,
    pub media_ready: bool,
    pub capture_available: bool,
    pub remote_input_ready: bool,
    pub first_frame_pending: bool,
    pub transition_idr_pending: bool,
    pub viewport_idr_pending: bool,
}

impl StreamPhase {
    pub fn drop_ready(&self) -> bool {
        self.application_ready && self.media_ready && self.capture_available
    }

    pub fn preview_ready(&self) -> bool {
        self.drop_ready()
            && self.remote_input_ready
            && !self.first_frame_pending
            && !self.transition_idr_pending
            && !self.viewport_idr_pending
    }
}

/// A drop binds to the stream the viewer is on. On the WSS route that is the active WSS
/// epoch; on the WebRTC route there is no WSS media, so it is the authenticated viewer epoch
/// (the one the file service pairs on) once ICE is connected. Either way a drop carrying
/// another epoch, or arriving before the route is up, is refused.
pub fn drop_media_binding<'a>(
    wss_active: bool,
    wss_epoch: Option<&'a str>,
    rtc_connected: bool,
    viewer_epoch: Option<&'a str>,
) -> DropMediaBinding<'a> {
    if wss_active {
        DropMediaBinding {
            ready: true,
            epoch: wss_epoch,
        }
    } else {
        DropMediaBinding {
            ready: rtc_connected,
            epoch: viewer_epoch,
        }
    }
}

/// The stream a drop is checked against: whether it is up, its epoch, the media generation and
/// the viewport revision now.
pub struct DropStream<'a> {
    pub ready: bool,
    pub epoch: Option<&'a str>,
    pub generation: u32,
    pub revision: u32,
}

impl DropStream<'_> {
    /// Whether a preview point taken in this stream and view is still good.
    pub fn accepts(&self, epoch: &str, point: crate::file_transfer::DropPoint) -> bool {
        self.ready
            && self.epoch == Some(epoch)
            && point.generation == self.generation
            && point.viewport_revision == self.revision
    }

    /// This stream as it was when a drop's first offer arrived (the current view if unknown).
    pub fn at_offer(&self, log: &ViewLog, arrived: std::time::Instant) -> DropStream<'_> {
        let (generation, revision) = log.at(arrived).unwrap_or((self.generation, self.revision));
        DropStream {
            ready: self.ready,
            epoch: self.epoch,
            generation,
            revision,
        }
    }

    /// Why a drop already offered is stopped, or `None`. After an accepted offer only the session
    /// ending, the desktop or the monitor it was aimed at going away (`monitor_moved`) end it; the
    /// view, its first frame and the quality do not.
    pub fn later_rejection(
        &self,
        desktop: bool,
        epoch: &str,
        point: DropPoint,
        monitor_moved: bool,
    ) -> Option<String> {
        let reason = self.rejection(desktop, epoch, point, false);
        reason
            .or(monitor_moved.then_some("drop-monitor-changed"))
            .map(String::from)
    }

    /// Why a drop is refused, or `None`. The view the point was taken in is checked once, as the
    /// drop is offered (`offered`): the point is a fixed place on the desktop from then on, so a
    /// view that moves while the files are staged does not matter, however long that takes. Later
    /// checks (`offered` false) only look at the stream and the desktop.
    pub fn rejection(
        &self,
        desktop: bool,
        epoch: &str,
        point: DropPoint,
        offered: bool,
    ) -> Option<&'static str> {
        let moved = (point.generation, point.viewport_revision) != (self.generation, self.revision);
        if !desktop {
            Some("drop-desktop-unavailable")
        } else if !self.ready || self.epoch != Some(epoch) {
            Some("drop-not-ready")
        } else if offered && moved {
            Some("drop-stale-view")
        } else {
            None
        }
    }
}

/// The media generation and viewport revision the PC was at, by time, for the last few changes:
/// the view a drop was offered in is the one that held when its first offer arrived.
#[derive(Default)]
pub struct ViewLog(std::collections::VecDeque<(std::time::Instant, u32, u32)>);

impl ViewLog {
    pub fn record(&mut self, now: std::time::Instant, generation: u32, revision: u32) {
        if self
            .0
            .back()
            .is_none_or(|&(_, g, r)| (g, r) != (generation, revision))
        {
            self.0.push_back((now, generation, revision));
            if self.0.len() > 16 {
                self.0.pop_front();
            }
        }
    }

    /// The view that held at `when`, or `None` before the log begins.
    pub fn at(&self, when: std::time::Instant) -> Option<(u32, u32)> {
        let last = self.0.iter().rev().find(|(since, ..)| *since <= when);
        last.map(|&(_, generation, revision)| (generation, revision))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Tweak = fn(&mut StreamPhase);
    const EPOCH: &str = "0123456789abcdef0123456789abcdef";

    fn phase(tweak: Tweak) -> StreamPhase {
        let mut phase = StreamPhase {
            application_ready: true,
            media_ready: true,
            capture_available: true,
            remote_input_ready: true,
            first_frame_pending: false,
            transition_idr_pending: false,
            viewport_idr_pending: false,
        };
        tweak(&mut phase);
        phase
    }

    fn stream(phase: &StreamPhase, generation: u32, revision: u32) -> DropStream<'static> {
        DropStream {
            ready: phase.drop_ready(),
            epoch: Some(EPOCH),
            generation,
            revision,
        }
    }

    fn point(generation: u32, viewport_revision: u32) -> DropPoint {
        DropPoint {
            x: 10,
            y: 20,
            generation,
            viewport_revision,
        }
    }

    #[test]
    fn after_an_accepted_offer_only_the_session_the_desktop_or_the_monitor_ends_a_drop() {
        let offered_at = point(7, 5);
        // Offered in the current view: accepted. Offered in an outdated one: refused.
        let quiet = phase(|_| {});
        assert_eq!(
            stream(&quiet, 7, 5).rejection(true, EPOCH, offered_at, true),
            None
        );
        for outdated in [point(7, 4), point(6, 5)] {
            let refused = stream(&quiet, 7, 5).rejection(true, EPOCH, outdated, true);
            assert_eq!(refused, Some("drop-stale-view"));
        }
        // While the files are staged the view moves, its first frame is pending, the quality
        // changes: the drop goes on.
        let busy: [Tweak; 5] = [
            |phase| phase.viewport_idr_pending = true,
            |phase| phase.first_frame_pending = true,
            |phase| phase.transition_idr_pending = true,
            |phase| phase.remote_input_ready = false,
            |phase| {
                phase.viewport_idr_pending = true;
                phase.transition_idr_pending = true;
            },
        ];
        for tweak in busy {
            let phase = phase(tweak);
            let later = stream(&phase, 9, 8).later_rejection(true, EPOCH, offered_at, false);
            assert_eq!(later, None);
            assert!(
                !phase.preview_ready(),
                "the hover preview does wait for a picture"
            );
        }
        // These end it, each with its reason: (what changed, desktop usable, monitor moved).
        let gone: [(Tweak, bool, bool, &str); 5] = [
            (
                |phase| phase.application_ready = false,
                true,
                false,
                "drop-not-ready",
            ),
            (
                |phase| phase.media_ready = false,
                true,
                false,
                "drop-not-ready",
            ),
            (
                |phase| phase.capture_available = false,
                true,
                false,
                "drop-not-ready",
            ),
            (|_| {}, false, false, "drop-desktop-unavailable"),
            (|_| {}, true, true, "drop-monitor-changed"),
        ];
        for (tweak, desktop, moved, reason) in gone {
            let phase = phase(tweak);
            let ended = stream(&phase, 9, 8).later_rejection(desktop, EPOCH, offered_at, moved);
            assert_eq!(ended.as_deref(), Some(reason));
        }
        let other = stream(&quiet, 9, 8).later_rejection(true, "another", offered_at, false);
        assert_eq!(other.as_deref(), Some("drop-not-ready"));
    }

    #[test]
    fn the_view_an_offer_arrived_in_is_the_one_in_force_then_though_the_files_came_later() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let mut log = ViewLog::default();
        log.record(start, 7, 5);
        log.record(start + Duration::from_millis(100), 9, 8);
        assert_eq!(log.at(start + Duration::from_millis(50)), Some((7, 5)));
        assert_eq!(log.at(start + Duration::from_millis(150)), Some((9, 8)));
    }

    #[test]
    fn webrtc_route_binds_to_the_viewer_epoch_and_wss_keeps_its_own() {
        let viewer = Some("0123456789abcdef0123456789abcdef");
        let wss = Some("fedcba9876543210fedcba9876543210");
        // WebRTC: no WSS media or epoch; ready once ICE is up, bound to the viewer epoch.
        let rtc = drop_media_binding(false, None, true, viewer);
        assert_eq!(
            rtc,
            DropMediaBinding {
                ready: true,
                epoch: viewer
            }
        );
        // Not connected yet: not ready.
        assert!(!drop_media_binding(false, None, false, viewer).ready);
        // WSS: the WSS epoch wins and the viewer epoch is not used.
        let on_wss = drop_media_binding(true, wss, false, viewer);
        assert_eq!(
            on_wss,
            DropMediaBinding {
                ready: true,
                epoch: wss
            }
        );
    }
}
