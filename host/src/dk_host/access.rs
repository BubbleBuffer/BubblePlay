//! Admission of one authenticated viewer: unattended devices connect at once, devices set to
//! "ask first" wait for the owner's answer on the PC. See `docs/architecture/device-access.md`.
//!
//! The gate is `Gate::admitted`. Until it is true `HostProtocol::consume` drops every endpoint
//! message except ping, pong, bye and caps, and `application_ready`, `viewer_has_cap` and
//! `viewer_epoch` answer nothing, so no transport can start media, input, clipboard, files,
//! previews or the window list before the owner allowed the connection.

use base64::Engine as _;
use rand_core::{OsRng, RngCore};

use super::*;
use crate::trusted_devices::Access;

/// How long the owner has to answer. No answer counts as no.
pub const ASK_WINDOW: Duration = Duration::from_secs(30);
/// After a Deny or an unanswered popup the same device is answered at once, without a popup.
pub const COOLDOWN: Duration = Duration::from_secs(15);
/// How long after a drop the same session may come back without being asked again.
pub const RESUME_WINDOW: Duration = Duration::from_secs(60);
/// Capability a viewer lists in its ctl `caps` when it understands the `approval` messages.
pub const CAP_APPROVAL: &str = "approval-v1";

#[derive(Debug, Default, PartialEq, Eq)]
enum Phase {
    /// No viewer, or one that is not yet decided in either direction.
    #[default]
    Closed,
    /// Authenticated, device set to ask, waiting for the viewer's first ctl `caps`.
    Undecided {
        deadline: Instant,
    },
    /// The popup is up.
    Waiting {
        id: String,
        deadline: Instant,
    },
    Admitted,
}

#[derive(Debug)]
struct Resume {
    id: String,
    public: String,
    token: String,
    /// `None` while the allowed session is connected, else when it dropped.
    dropped: Option<Instant>,
}

#[derive(Debug)]
struct Cooldown {
    id: String,
    until: Instant,
    outcome: &'static str,
}

#[derive(Debug, Default)]
pub struct Gate {
    phase: Phase,
    /// The first ctl `caps` of a viewer that is still waiting, applied only on admission.
    held_caps: Option<String>,
    resume: Option<Resume>,
    cooldown: Option<Cooldown>,
}

/// What outlives one `HostProtocol`: the PC's own relay connection can drop (a relay restart)
/// and a new `HostProtocol` is made for the next one. It travels in the shared `HostEnds`, in
/// memory only, and holds the resume token and the cool-down, nothing the relay can influence.
#[derive(Debug, Default)]
pub struct Carry {
    resume: Option<Resume>,
    cooldown: Option<Cooldown>,
}

fn lock(ui: &SharedDevicesUi) -> std::sync::MutexGuard<'_, HostEnds> {
    ui.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Gate {
    /// The gate of a new connection to the relay: the carried token and cool-down, as far as
    /// they still hold. The 60 seconds keep counting from the first cut, and the device must
    /// still be paired, still set to ask and still have the same key.
    pub(super) fn restored(ui: &SharedDevicesUi, trusted: &TrustedDevices) -> Self {
        let now = Instant::now();
        let carry = std::mem::take(&mut lock(ui).access_carry);
        let resume = carry.resume.filter(|resume| {
            resume
                .dropped
                .is_some_and(|at| now.saturating_duration_since(at) <= RESUME_WINDOW)
                && trusted
                    .get_matching(&resume.id, &resume.public)
                    .is_some_and(|device| matches!(device.access, Access::Ask))
        });
        let cooldown = carry.cooldown.filter(|cool| now < cool.until);
        Self {
            resume,
            cooldown,
            ..Self::default()
        }
    }

    /// Test helper: the resume token's clock ran `by` longer.
    #[cfg(test)]
    pub(super) fn age_resume(&mut self, by: Duration) {
        if let Some(at) = self.resume.as_mut().and_then(|r| r.dropped.as_mut()) {
            *at -= by;
        }
    }

    pub fn admitted(&self) -> bool {
        self.phase == Phase::Admitted
    }

    /// The device's resume token ends: revoke, or the viewer said bye.
    pub fn forget_resume(&mut self) {
        self.resume = None;
    }

    pub fn forget_resume_of(&mut self, id: &str) {
        if self.resume.as_ref().is_some_and(|resume| resume.id == id) {
            self.resume = None;
        }
    }

    /// Test helper: the cool-down is over.
    #[cfg(test)]
    pub(super) fn expire_cooldown(&mut self) {
        self.cooldown = None;
    }

    pub(super) fn resume_matches(&self, id: &str, public: &str, token: &str, now: Instant) -> bool {
        self.resume.as_ref().is_some_and(|resume| {
            resume.id == id
                && resume.public == public
                && same_token(&resume.token, token)
                && resume
                    .dropped
                    .is_none_or(|at| now.saturating_duration_since(at) <= RESUME_WINDOW)
        })
    }
}

/// Compares without stopping at the first differing byte.
fn same_token(known: &str, given: &str) -> bool {
    let (known, given) = (known.as_bytes(), given.as_bytes());
    let mut diff = known.len() ^ given.len();
    for index in 0..known.len().min(given.len()) {
        diff |= usize::from(known[index] ^ given[index]);
    }
    diff == 0
}

fn mint_token() -> Option<String> {
    let mut bytes = [0u8; 16];
    OsRng.try_fill_bytes(&mut bytes).ok()?;
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

impl HostProtocol {
    /// Called when the signed handshake verified (never for a pairing peer).
    pub(super) fn admission_established(&mut self, viewer: &dk_session::Viewer, now: Instant) {
        let access = self
            .trusted
            .get(&viewer.id)
            .map_or(Access::Ask, |device| device.access);
        match access {
            Access::Open => {
                self.gate.phase = Phase::Admitted;
                self.start_upload(&viewer.id, &viewer.caps);
            }
            Access::Ask => {
                tracing::info!(viewer = %viewer.id, "access: device is set to ask first");
                self.gate.phase = Phase::Undecided {
                    deadline: now + ASK_WINDOW,
                };
            }
        }
    }

    pub(super) fn start_upload(&mut self, id: &str, caps: &[String]) {
        let offered = caps.iter().any(|cap| cap == CAP_CLIENT_LOGS);
        let name = self
            .trusted
            .get(id)
            .map(|device| device.name.clone())
            .unwrap_or_else(|| UNNAMED_DEVICE.into());
        if let Some(upload) = self.upload.as_mut() {
            upload.start(id, &name, offered);
        }
    }

    /// The viewer's first ctl `caps` arrived (`json` is it). Nothing in it is applied (device
    /// name, capabilities) until the viewer is admitted.
    pub(super) fn access_first_caps(&mut self, json: &str, now: Instant) {
        match self.gate.phase {
            Phase::Admitted => {
                self.apply_first_caps(json);
                if self.viewer_caps.iter().any(|cap| cap == CAP_APPROVAL) {
                    self.send_approval(json!({"type": "approval", "state": "allowed"}));
                }
            }
            Phase::Undecided { .. } => {
                let value = serde_json::from_str::<Value>(json).ok();
                let understands = value
                    .as_ref()
                    .and_then(|value| value["caps"].as_array())
                    .is_some_and(|caps| caps.iter().any(|cap| cap.as_str() == Some(CAP_APPROVAL)));
                if !understands {
                    self.refuse_unaware_viewer();
                    return;
                }
                let token = value.and_then(|value| value["resume"].as_str().map(str::to_owned));
                self.gate.held_caps = Some(json.to_owned());
                self.decide(token.as_deref(), now);
            }
            Phase::Closed | Phase::Waiting { .. } => {}
        }
    }

    /// The first `caps` of an admitted viewer: its name and capabilities count now.
    fn apply_first_caps(&mut self, json: &str) {
        self.begin_session_log(session_log::viewer_kind(json));
        self.update_name(json);
        self.note_viewer_caps(json);
    }

    /// A viewer from before this setting cannot be asked, so it is not let in.
    fn refuse_unaware_viewer(&mut self) {
        tracing::warn!(
            viewer = self.peer_viewer.as_deref().unwrap_or("unknown"),
            "access: device is set to ask first and its app is too old to be asked; refused"
        );
        let error = json!({
            "type": "error",
            "code": "cap-missing",
            "message": "This PC asks before this device connects. Update BubblePlay on this device.",
        });
        if let Ok(envelope) = self.session.seal_text("error", &error.to_string()) {
            if let Ok(value) = serde_json::from_str(&envelope) {
                self.effects.push(Effect::Send(value));
            }
        }
        self.end_peer(End::Stopped("access: viewer cannot be asked"));
    }

    fn decide(&mut self, token: Option<&str>, now: Instant) {
        let Some(viewer) = self.session.viewer().cloned() else {
            return;
        };
        let public = URL_SAFE_NO_PAD.encode(viewer.public);
        if let Some(cool) = self
            .gate
            .cooldown
            .as_ref()
            .filter(|cool| cool.id == viewer.id && now < cool.until)
        {
            let outcome = cool.outcome;
            let retry = cool.until.saturating_duration_since(now).as_secs() + 1;
            tracing::info!(viewer = %viewer.id, "access: repeated attempt during the cool-down");
            self.send_approval(json!({
                "type": "approval", "state": outcome, "retryInSecs": retry,
            }));
            self.end_peer(End::Stopped("access: cool-down"));
            return;
        }
        if token.is_some_and(|token| self.gate.resume_matches(&viewer.id, &public, token, now)) {
            tracing::info!(viewer = %viewer.id, "access: the same session came back; not asked again");
            self.admit_ask_viewer(&viewer.id, &public);
            return;
        }
        let name = self
            .trusted
            .get(&viewer.id)
            .map(|device| device.name.clone())
            .unwrap_or_else(|| UNNAMED_DEVICE.into());
        tracing::info!(viewer = %viewer.id, "access: asking the owner");
        self.gate.phase = Phase::Waiting {
            id: viewer.id.clone(),
            deadline: now + ASK_WINDOW,
        };
        self.effects.push(Effect::Ui(DevicesEvent::AccessRequest {
            id: viewer.id,
            name,
            expires_at: SystemTime::now() + ASK_WINDOW,
        }));
        self.send_approval(json!({
            "type": "approval", "state": "waiting", "seconds": ASK_WINDOW.as_secs(),
        }));
    }

    /// Admits the ask-device viewer and hands it a fresh resume token.
    fn admit_ask_viewer(&mut self, id: &str, public: &str) {
        let Some(token) = mint_token() else {
            tracing::warn!("access: no randomness for a resume token; refusing the viewer");
            self.end_peer(End::Stopped("access: no randomness"));
            return;
        };
        self.gate.phase = Phase::Admitted;
        if let Some(held) = self.gate.held_caps.take() {
            self.apply_first_caps(&held);
        }
        self.gate.resume = Some(Resume {
            id: id.to_owned(),
            public: public.to_owned(),
            token: token.clone(),
            dropped: None,
        });
        self.send_approval(json!({"type": "approval", "state": "allowed", "resume": token}));
        let caps = self.viewer_caps.clone();
        self.start_upload(id, &caps);
        self.queue_list();
    }

    fn waiting_for(&self, id: &str) -> bool {
        matches!(&self.gate.phase, Phase::Waiting { id: waiting, .. } if waiting == id)
    }

    pub(super) fn access_allow(&mut self, id: &str) {
        if !self.waiting_for(id) {
            self.record_drop("stale access decision");
            return;
        }
        let Some(viewer) = self.session.viewer().cloned() else {
            return;
        };
        tracing::info!(viewer = %id, "access: the owner allowed the connection");
        self.effects
            .push(Effect::Ui(DevicesEvent::AccessEnded { id: id.to_owned() }));
        self.admit_ask_viewer(id, &URL_SAFE_NO_PAD.encode(viewer.public));
    }

    pub(super) fn access_deny(&mut self, id: &str, now: Instant) {
        if !self.waiting_for(id) {
            self.record_drop("stale access decision");
            return;
        }
        tracing::info!(viewer = %id, "access: the owner denied the connection");
        self.finish_unanswered(id, "denied", now);
    }

    /// Deny and no answer end the same way: the viewer is told, the device cools down.
    fn finish_unanswered(&mut self, id: &str, outcome: &'static str, now: Instant) {
        // After a Deny or no answer only a fresh popup followed by Allow lets the device in.
        self.gate.forget_resume();
        self.gate.cooldown = Some(Cooldown {
            id: id.to_owned(),
            until: now + COOLDOWN,
            outcome,
        });
        self.send_approval(json!({
            "type": "approval", "state": outcome, "retryInSecs": COOLDOWN.as_secs(),
        }));
        // reset_peer (through end_peer) closes the popup.
        self.end_peer(End::Stopped("access: not allowed"));
    }

    /// Called from `poll`: the owner's 30 seconds ran out.
    pub(super) fn access_poll(&mut self, now: Instant) {
        let due = match &self.gate.phase {
            Phase::Waiting { id, deadline } if now >= *deadline => Some(Some(id.clone())),
            Phase::Undecided { deadline } if now >= *deadline => Some(None),
            _ => None,
        };
        match due {
            Some(Some(id)) => {
                tracing::info!(viewer = %id, "access: no answer from the owner");
                self.finish_unanswered(&id, "timeout", now);
            }
            Some(None) => self.end_peer(End::Stopped("access: the viewer never sent its caps")),
            None => {}
        }
    }

    /// Any peer reset: closes a popup that is still up and starts the resume window.
    pub(super) fn access_reset(&mut self, now: Instant) {
        self.gate.held_caps = None;
        match std::mem::take(&mut self.gate.phase) {
            Phase::Waiting { id, .. } => {
                self.effects
                    .push(Effect::Ui(DevicesEvent::AccessEnded { id }));
            }
            Phase::Admitted => {
                if let Some(resume) = self.gate.resume.as_mut() {
                    resume.dropped.get_or_insert(now);
                }
            }
            Phase::Closed | Phase::Undecided { .. } => {}
        }
    }

    fn send_approval(&mut self, value: Value) {
        match self.session.seal_text("approval", &value.to_string()) {
            Ok(envelope) => match serde_json::from_str(&envelope) {
                Ok(value) => self.effects.push(Effect::Send(value)),
                Err(error) => tracing::warn!(%error, "sealed approval is not JSON"),
            },
            Err(error) => {
                tracing::warn!(%error, "sealing an approval message failed; ending the viewer");
                self.terminate();
            }
        }
    }
}

impl Drop for HostProtocol {
    /// The connection to the relay ended. An unanswered request ends with it (the popup closes
    /// and the device is asked again); the resume token and the cool-down go to the next one.
    fn drop(&mut self) {
        if let Phase::Waiting { id, .. } = &self.gate.phase {
            self.show(DevicesEvent::AccessEnded { id: id.clone() });
        }
        self.access_reset(Instant::now());
        let carry = Carry {
            resume: self.gate.resume.take(),
            cooldown: self.gate.cooldown.take(),
        };
        lock(&self.ui).access_carry = carry;
    }
}
