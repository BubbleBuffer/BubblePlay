//! Writing what the user changed while the session runs: mode, monitor, quality and Follow
//! active window.

use crate::net::endpoint::deny_message;
use crate::net::live::{follow_message, quality_message};
use super::*;

impl Session {
    /// A frame of `generation` passed the gate: input and the picture's crop follow it.
    pub(super) fn accept_generation(&mut self, generation: u32) {
        self.gate_generation = Some(generation);
        self.config.controls.sharp_frame(generation);
    }

    /// Write the user's queued mode, monitor, quality and follow commands on the `/ws` socket.
    /// Commands were already taken out of the shared state, so no lock is held here.
    pub(super) async fn drain_controls(&mut self, link: &mut Link) -> Result<bool, Halt> {
        let outbound = self.config.controls.take_outbound(&link.epoch.wire);
        let live = self.config.controls.live().take();
        let deny = self.config.controls.take_secure_deny();
        let sharp = self.config.controls.sharp_step(link.media.is_some());
        let sent = deny
            || sharp.request.is_some()
            || sharp.keyframe
            || outbound.mode.is_some()
            || outbound.pick.is_some()
            || live.quality.is_some()
            || live.follow.is_some()
            || !live.shortcuts.is_empty();
        if let Some(mode) = outbound.mode {
            // As `releaseInput` before `sendStreamMode("user-mode")`: held keys and buttons go first.
            if let Some(input) = self.config.input.clone() {
                input.release(self.local_epoch);
                // Flush the release barrier before the signaling mode command,
                // as the browser does on its input lane. When gated, next()
                // retains the barrier for the next admission.
                if let Some(release) = input.next() {
                    if self.send_input_packet(link, release.clone()).await? {
                        input.sent(true);
                    } else {
                        input.retry_front(release);
                    }
                }
            }
            let wire = stream_mode_wire(mode);
            link.signal
                .send(mode_control_message(&link.epoch.wire, wire))
                .await?;
            // Reconnects start in the mode the user last chose.
            self.config.stream_mode = Some(wire.to_owned());
            self.config
                .controls
                .mark_mode_written(outbound.mode_request);
        }
        if let Some(selector) = outbound.pick {
            link.signal
                .send(monitor_control_message(&link.epoch.wire, &selector))
                .await?;
        }
        if let Some(quality) = live.quality {
            let mode = self.config.stream_mode.as_deref().unwrap_or("work");
            link.signal
                .send(quality_message(&link.epoch.wire, link.epoch.codec, mode, quality))
                .await?;
        }
        if let Some(follow) = live.follow {
            link.signal
                .send(follow_message(&link.epoch.wire, follow))
                .await?;
        }
        if deny {
            link.signal.send(deny_message()).await?;
        }
        if let Some(request) = sharp.request {
            link.signal.send(request.message(&link.epoch.wire)).await?;
        }
        if sharp.keyframe {
            self.pending_keyframe = Some("viewport-transition-timeout".into());
        }
        self.send_shortcuts(&live.shortcuts);
        Ok(sent)
    }

    /// The Shortcuts menu's chords, as ordinary key packets on the input lane. Nothing is sent
    /// while input is not ready, as on the web.
    fn send_shortcuts(&self, shortcuts: &[crate::model::Shortcut]) {
        let Some(input) = self.config.input.as_ref() else {
            return;
        };
        for shortcut in shortcuts {
            let scancode = input.snapshot().scancode;
            for packet in shortcut.packets(scancode) {
                if !input.send(self.local_epoch, packet) {
                    break;
                }
            }
        }
    }
}
