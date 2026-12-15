//! Which media route and viewer epoch a native file drop is tied to.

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

    /// Why a drop is refused, or `None`. The view the point was taken in is checked once, when
    /// the drop is offered (`offered`): the point is a fixed place on the desktop from then on,
    /// so a view that moves while the files are staged does not matter, however long that takes.
    /// Later checks (`offered` false) only look at the stream and the desktop.
    pub fn rejection(
        &self,
        desktop: bool,
        epoch: &str,
        generation: u32,
        revision: u32,
        offered: bool,
    ) -> Option<&'static str> {
        if !desktop {
            Some("drop-desktop-unavailable")
        } else if !self.ready || self.epoch != Some(epoch) {
            Some("drop-not-ready")
        } else if offered && (generation != self.generation || revision != self.revision) {
            Some("drop-stale-view")
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_offered_in_an_outdated_view_is_refused_and_one_whose_view_moved_later_goes_on() {
        let epoch = "0123456789abcdef0123456789abcdef";
        let now = DropStream {
            ready: true,
            epoch: Some(epoch),
            generation: 7,
            revision: 5,
        };
        assert_eq!(
            now.rejection(true, epoch, 7, 4, true),
            Some("drop-stale-view")
        );
        assert_eq!(
            now.rejection(true, epoch, 6, 5, true),
            Some("drop-stale-view")
        );
        assert_eq!(now.rejection(true, epoch, 7, 5, true), None);
        // Staging takes a while and the view moves on: the offer was fine, so the drop goes on.
        let later = DropStream {
            ready: true,
            epoch: Some(epoch),
            generation: 9,
            revision: 8,
        };
        assert_eq!(later.rejection(true, epoch, 7, 5, false), None);
        // A stream that is gone still ends it.
        let gone = DropStream {
            ready: false,
            ..later
        };
        assert_eq!(
            gone.rejection(true, epoch, 7, 5, false),
            Some("drop-not-ready")
        );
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
