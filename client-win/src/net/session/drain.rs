//! Writing what the user changed while the session runs: mode, monitor, quality and Follow
//! active window.

use crate::net::endpoint::deny_message;
use crate::net::live::{follow_message, quality_message};
use super::*;

impl Session {
    /// A frame of `generation` passed the gate: input and the picture's crop follow it.
    pub(super) fn accept_generation(&mut self, generation: u32) {
        self.gate_generation = Some(generation);
        self.input_gate = Some(generation);
        self.config.controls.sharp_frame(generation);
    }

    /// Write the user's queued mode, monitor, quality and follow commands on the `/ws` socket.
    /// Commands were already taken out of the shared state, so no lock is held here.
    pub(super) async fn drain_controls(&mut self, link: &mut Link) -> Result<bool, Halt> {
        self.send_file_controls(link).await?;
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

    /// File transfer: the file socket follows this epoch, and the sealed `file-batch`,
    /// `file-batch-cancel` and `file-request` messages the transfers queued go out on `/ws`.
    async fn send_file_controls(&mut self, link: &mut Link) -> Result<(), Halt> {
        let files = self.config.controls.live().files().clone();
        let pc = self.config.viewer.pc().map(|pc| pc.to_string());
        let ready = self.config.input.as_ref().is_some_and(|input| input.snapshot().ready);
        files.sync(crate::net::files::Link {
            relay: &self.config.relay,
            pc,
            wire_epoch: &link.epoch.wire,
            ticket: &link.epoch.ticket,
            ready,
            seal: link.e2e.file_seal(),
        });
        for message in files.take_outbound() {
            link.signal.send(message).await?;
        }
        for line in files.take_notes() {
            self.stats.log_info(line);
        }
        Ok(())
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

/// Log and feedback messages go last: a loop turn that wrote or still holds control or input
/// work writes none. Video recovery (a pending keyframe request) never silences the log.
pub(super) fn logs_may_drain(controls_sent: bool, input_busy: bool) -> bool {
    !(controls_sent || input_busy)
}

#[cfg(test)]
mod log_priority_tests {
    use super::logs_may_drain;

    #[test]
    fn control_and_input_work_hold_logs_back_but_video_recovery_does_not() {
        assert!(logs_may_drain(false, false));
        assert!(!logs_may_drain(true, false));
        assert!(!logs_may_drain(false, true));
        assert!(!logs_may_drain(true, true));
    }
}
