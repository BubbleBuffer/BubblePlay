//! Handlers for relay controls on the media socket, desktop-state messages and the native input
//! controls (split out of `session.rs`).

use bp_device_key::phase2::{E2eError, CAP_FILE, CAP_MEDIA};

use super::*;
use crate::net::media_e2e::{MAX_REFUSALS, REFUSED_TEXT};

impl Session {
    /// The caps of the viewer's first `ctl` message: those of `auth-hello`, ask-first access and,
    /// when this app announces it, sealed media.
    pub(super) fn ctl_caps<'a>(&self, caps: &[&'a str]) -> Vec<&'a str> {
        let media = self.config.media_aead.then_some(CAP_MEDIA);
        let files = self.config.file_aead.then_some(CAP_FILE);
        caps.iter()
            .copied()
            .chain([super::super::approval::CAP_APPROVAL])
            .chain(media)
            .chain(files)
            .collect()
    }

    /// Relay controls on the media socket. Host text is only accepted in the
    /// shapes `validate_host_control` allows.
    pub(super) fn on_media_text(&mut self, link: &mut Link, text: &str) {
        match parse_relay_control(text) {
            Some(RelayControl::MediaPeer { present }) => {
                if present != link.epoch.host_present {
                    if let Some(audio) = &self.config.audio {
                        audio.reset_epoch(self.local_epoch);
                    }
                }
                if present && !link.epoch.host_present {
                    // Same as the browser: the host sends a keyframe once it sees the peer.
                    self.reset_gate("host-joined");
                }
                link.epoch.host_present = present;
            }
            Some(RelayControl::Pong) | Some(RelayControl::HelloOk { .. }) => {}
            None if validate_host_control(text) => {}
            None => count(&self.stats.rejected_controls),
        }
    }

    /// A media record that failed its checks: the log names the check, never the content. The
    /// error closes this media socket (the attempt ends and the reconnect follows); the third
    /// refusal in the run ends it with one plain error.
    pub(super) fn refuse_media(&mut self, error: E2eError) -> Halt {
        let check = error.log_name();
        self.e2ee_refusals += 1;
        self.stats.log_info(format!(
            "media refused {check} ({} of {MAX_REFUSALS})",
            self.e2ee_refusals
        ));
        if self.e2ee_refusals >= MAX_REFUSALS {
            Halt::Fatal(NetError::DeviceKeys(REFUSED_TEXT.to_owned()))
        } else {
            Halt::Transient(NetError::Protocol(check.to_owned()))
        }
    }

    /// A message arrived on the media socket: it proves the socket is alive, unless it is a
    /// sealed record left over from before the open record.
    pub(super) fn media_seen(&self, link: &mut Link, inbound: &Inbound) {
        let leftover = matches!(inbound, Inbound::Binary(data) if link.e2e.is_leftover(data));
        if let Some(media) = link.media.as_mut().filter(|_| !leftover) {
            media.last_seen = Instant::now();
        }
    }

    /// An audio packet was opened and handed to the decoder: count it, and log the count at the
    /// first packet and every 512th, so a run can show sealed audio arriving.
    pub(super) fn audio_delivered(&self) {
        let delivered = &self.stats.bpa1_delivered;
        let total = delivered.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if total == 1 || total & 511 == 0 {
            let line = format!("audio packets delivered to the decoder: {total}");
            self.stats.log_info(line);
        }
    }

    /// A media socket that has gone five seconds without a valid open record is refused as
    /// `e2ee-open`, like a bad one.
    pub(super) fn check_pre_open(&mut self, link: &Link) -> Result<(), Halt> {
        if link.e2e.pre_open_expired(Instant::now()) {
            return Err(self.refuse_media(E2eError::Open));
        }
        Ok(())
    }

    pub(super) fn input_control(&mut self, text: &str) -> bool {
        if self.config.input.is_none() || text.len() > 16384 {
            return false;
        }
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return false;
        };
        match value["type"].as_str() {
            Some("input-capabilities") => {
                input_capabilities(&self.config.controls, self.config.input.as_ref(), &value);
                true
            }
            Some("input-status") => input_status(&self.config.controls, &value),
            _ => false,
        }
    }

    /// `desktop-state` regates the first frame whether or not native input is configured.
    /// A switch to `unavailable` and back reopens the RTP admission gate on the same peer.
    pub(super) fn desktop_state(&mut self, link: &mut Link, value: &Value) {
        link.epoch.desktop_available = value["state"] == "active";
        desktop_kind(&self.config.controls, value);
        if let Some(input) = value["input"].as_str() {
            if matches!(input, "enabled" | "suspended" | "read-only") {
                link.epoch.desktop_enabled = input == "enabled";
            }
        }
        if link
            .epoch
            .regate_desktop(value["generation"].as_u64(), self.timing.first_frame)
        {
            // Close the producer gate now: unavailable and active can arrive
            // before the next tick, and a fast decode must not preserve input
            // queued for the old desktop through that transition.
            if let Some(input) = &self.config.input {
                // A monitor switch keeps held input (browser inputTransitionHold);
                // the transport gate still closes now. Other changes release.
                if is_monitor_transition(value) {
                    input.hold_for_monitor();
                } else {
                    input.set_ready(false);
                }
            }
            self.reset_gate("desktop-state");
            if let Some(peer) = &mut link.rtc {
                peer.startup.ready = false;
                peer.startup.request_sent(Instant::now());
                // A new desktop generation requires the host's RTP
                // admission boundary; buffered old desktop media must
                // never reopen native input on the new desktop.
                link.epoch.rtc_require_admission = link.epoch.desktop_generation.is_some();
                link.epoch.rtc_admitted_timestamp = None;
            }
        }
    }
}

/// The `caps` strings of a `caps` control message.
pub(super) fn caps_list(value: &Value) -> Vec<String> {
    value["caps"]
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}
