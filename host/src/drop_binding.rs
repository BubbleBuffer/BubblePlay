//! Which media route and viewer epoch a native file drop is tied to.

use crate::file_transfer::DropPoint;

/// The route-specific half of "is a drop allowed now".
#[derive(Debug, PartialEq, Eq)]
pub struct DropMediaBinding<'a> {
    pub ready: bool,
    pub epoch: Option<&'a str>,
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

    /// Why a drop already offered is stopped, or `None`: the view no longer counts.
    pub fn later_rejection(&self, desktop: bool, epoch: &str, point: DropPoint) -> Option<String> {
        self.rejection(desktop, epoch, point, false)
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

    #[test]
    fn a_drop_offered_in_an_outdated_view_is_refused_and_one_whose_view_moved_later_goes_on() {
        use std::time::{Duration, Instant};
        let epoch = "0123456789abcdef0123456789abcdef";
        let point = |generation, viewport_revision| DropPoint {
            x: 10,
            y: 20,
            generation,
            viewport_revision,
        };
        let stream = |generation, revision, ready| DropStream {
            ready,
            epoch: Some(epoch),
            generation,
            revision,
        };
        let now = stream(7, 5, true);
        assert_eq!(
            now.rejection(true, epoch, point(7, 4), true),
            Some("drop-stale-view")
        );
        assert_eq!(
            now.rejection(true, epoch, point(6, 5), true),
            Some("drop-stale-view")
        );
        assert_eq!(now.rejection(true, epoch, point(7, 5), true), None);
        // Staging takes a while and the view moves on: the offer was fine, so the drop goes on.
        let later = stream(9, 8, true);
        assert_eq!(later.rejection(true, epoch, point(7, 5), false), None);
        // A stream that is gone still ends it.
        let gone = stream(9, 8, false);
        assert_eq!(
            gone.rejection(true, epoch, point(7, 5), false),
            Some("drop-not-ready")
        );
        // The view the offer arrived in is the one in force then, though the files came later.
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
