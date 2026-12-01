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

#[cfg(test)]
mod tests {
    use super::*;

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
