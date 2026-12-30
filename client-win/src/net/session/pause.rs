//! Minimized: picture and sound stop, the connection stays. The host stops capture when the
//! viewer's media path goes while signaling stays up.

use super::*;

/// The route media comes back on.
#[derive(Clone, Copy, Debug)]
pub(super) enum Paused {
    /// A new `/media-ws` socket in the same epoch.
    Wss,
    /// A new peer. The host ignores a second offer in one epoch, so this takes a new epoch.
    Rtc,
}

impl Session {
    /// Minimized while reconnecting: the media path of a new epoch waits until the window is back.
    pub(super) fn paused_route(&self, rtc: bool) -> Option<Paused> {
        let route = if rtc { Paused::Rtc } else { Paused::Wss };
        self.config.paused.load(Relaxed).then_some(route)
    }

    /// Apply a change of the pause flag to this epoch.
    pub(super) async fn follow_pause(
        &mut self,
        endpoint: &RelayEndpoint,
        link: &mut Link,
        media_rx: &mut Option<Source>,
    ) -> Result<(), Halt> {
        match (self.config.paused.load(Relaxed), link.paused) {
            (true, None) => {
                self.pause_media(link, media_rx).await;
                self.stats.log_info("media paused: minimized".to_owned());
            }
            (false, Some(Paused::Rtc)) => return Err(Halt::Resume),
            (false, Some(Paused::Wss)) => {
                self.stats.log_info("media resumed".to_owned());
                link.paused = None;
                self.start_wss(endpoint, link, media_rx).await?;
                // A desktop that went away meanwhile has no picture to wait for.
                if !link.epoch.desktop_available {
                    link.epoch.first_frame_deadline = None;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Let go of held keys and buttons and close input, while there is still a path for it.
    pub(super) async fn release_input(&mut self, link: &mut Link) {
        if let Some(input) = self.config.input.clone() {
            input.set_ready(false);
            if self
                .send_input_packet(link, vec![6])
                .await
                .is_ok_and(|sent| sent)
            {
                input.sent(true);
            }
        }
    }

    async fn pause_media(&mut self, link: &mut Link, media_rx: &mut Option<Source>) {
        self.release_input(link).await;
        let route = match (link.media.take(), media_rx.take()) {
            // A peer kept from a WebRTC fallback carries no media and stays.
            (Some(mut media), Some(mut rx)) => {
                close_lane(&mut media, &mut rx).await;
                Paused::Wss
            }
            _ => {
                if let Some(mut peer) = link.rtc.take() {
                    // One more turn, so the release above leaves before the peer goes.
                    peer.pump().await.ok();
                    peer.rtc.disconnect();
                }
                link.binder = None;
                link.pending_bind = None;
                Paused::Rtc
            }
        };
        link.paused = Some(route);
        // The next media socket opens with its own open record.
        link.e2e.new_socket();
        link.epoch.first_frame_pending = false;
        link.epoch.first_frame_deadline = None;
        self.pending_keyframe = None;
        // A half-assembled access unit must not come out later.
        self.rtp_ingress = crate::net::webrtc::ingress::Ingress::new(Instant::now());
        // The decoder drops what it queued, and the next picture starts from a keyframe.
        self.reset_gate("paused");
        if let Some(audio) = &self.config.audio {
            audio.reset_epoch(self.local_epoch);
        }
    }
}
