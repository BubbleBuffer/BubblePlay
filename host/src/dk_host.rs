//! Host-side ownership of pairing, trust persistence and the device-key session.
//! The UI and signaling socket consume ordered effects; secret values never go to logs.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use bp_device_key::phase2::{ChannelMode, E2eKeys, PairingCode, CAP_MEDIA};
use serde_json::{json, Value};

use crate::devices_ui_api::{pair_qr_uri, DeviceRow, DevicesCommand, DevicesEvent, HostEnds};
use crate::dk_session::{
    self, End, Event, OsRandomness, Randomness, Session, SessionConfig, Trusted,
};
use crate::log_upload::{self, LogUpload, CAP_CLIENT_LOGS};
use crate::trusted_devices::{self, TrustedDevices, UNNAMED_DEVICE};

mod access;
#[cfg(test)]
mod access_tests;
#[cfg(test)]
mod media_e2ee_tests;
mod uploads;
pub use access::{Carry as AccessCarry, CAP_APPROVAL};

/// Whether this host lists `media-aead-v1` in its ctl `caps`. Off until the browser viewer and
/// Android can open sealed media too (relay-e2ee.md, Rollout): a side announces a cap only when
/// the viewers it serves handle it. Tests build sessions with the cap on through
/// [`HostProtocol::with_store_options`].
pub const ANNOUNCE_MEDIA_AEAD: bool = false;

/// How the host may carry media on the WSS socket for the current viewer.
pub enum MediaWire {
    /// The viewer's `caps` has not arrived: no media byte may be sent yet.
    NotReady,
    /// Both sides do not list `media-aead-v1`: today's unsealed BPV4 and BPA1 frames.
    Plain,
    /// Both sides list it: every frame is sealed under these keys.
    Sealed(Arc<E2eKeys>),
}

pub type SharedDevicesUi = Arc<Mutex<HostEnds>>;

pub enum Effect {
    Send(Value),
    Ui(DevicesEvent),
    Park,
    Bound,
}

/// A fixed label for why a session ended, for the park log.
fn end_cause(reason: End) -> &'static str {
    match reason {
        End::Protocol(cause) | End::Auth(cause) | End::Ctl(cause) | End::Refused(cause) => cause,
        End::DtlsBindRequired => "dtls-bind-required",
        End::PairCodeMismatch => "pair-code-mismatch",
        End::PairDenied => "pair-denied",
        End::PairSaveFailed => "pair-save-failed",
        End::PairFinished => "pair-finished",
        End::Stopped(cause) => cause,
        End::PeerReset => "peer-reset",
    }
}

pub enum Inbound {
    Json(String),
    Input(Vec<u8>),
}

struct PairWindow {
    code: PairingCode,
    deadline: Instant,
    claimed: bool,
}

pub fn admit_message(ids: impl IntoIterator<Item = String>) -> Value {
    json!({"type":"admit", "viewers":ids.into_iter().collect::<Vec<_>>(), "remotePairing":false})
}

pub fn pair_open_message(code: &PairingCode, pc: &bp_device_key::DeviceId) -> Value {
    json!({"type":"pair-open", "admit":URL_SAFE_NO_PAD.encode(code.admit_hash(pc))})
}

pub fn pair_close_message() -> Value {
    json!({"type":"pair-close"})
}

const PAIR_WINDOW: Duration = Duration::from_secs(300);
const DROP_LOG_INTERVAL: Duration = Duration::from_secs(1);
const MAX_COMMANDS_PER_POLL: usize = 64;
const MAX_WIRE_BYTES: usize = 512 * 1024;

/// Owns the trust file, the PC's pairing window and one viewer session. The caller must drain
/// effects after every mutating call, in order, before accepting another viewer message.
/// `Park` fences old media/input work; it does not close the PC's signaling socket.
pub struct HostProtocol {
    session: Session,
    pc_id: bp_device_key::DeviceId,
    origin: String,
    trusted: TrustedDevices,
    ui: SharedDevicesUi,
    pairing: Option<PairWindow>,
    peer_pairing: bool,
    epoch: Option<String>,
    /// The device ID of the pair request the UI is deciding on, if any.
    waiting_decision: Option<String>,
    first_ctl_seen: bool,
    offer_seen: bool,
    answer_seen: bool,
    dtls_seen: bool,
    effects: Vec<Effect>,
    last_drop_log: Option<Instant>,
    dropped: u64,
    /// The current viewer's claimed device ID, kept for the pairing log after its session ends.
    peer_viewer: Option<String>,
    /// When the current viewer's peer-joined arrived, for the leave log.
    joined_at: Option<Instant>,
    /// Why the last `Park` effect was queued; the host loop logs it with its own call-site label.
    park_cause: &'static str,
    /// Receiving side of the client log and feedback upload; `None` when the logs directory is
    /// unusable (the `client-logs-v1` capability is then not advertised).
    upload: Option<LogUpload>,
    /// An `auth-hello` that arrived before its `peer-joined` (the relay can deliver them in that
    /// order after a re-registration), held briefly and verified like any other hello once the
    /// peer-joined arrives.
    early_hello: Option<(String, Instant)>,
    /// The caps the authenticated viewer advertised (auth-hello and later ctl `caps`).
    viewer_caps: Vec<String>,
    /// Whether the authenticated viewer may start anything: see `access`.
    gate: access::Gate,
}

/// How long an early `auth-hello` waits for its `peer-joined`.
pub const EARLY_HELLO_WINDOW: Duration = Duration::from_secs(3);

impl HostProtocol {
    /// A damaged trust file is an error, never an empty replacement list. The UI receives the
    /// load error even when startup cannot proceed.
    pub fn open(
        identity: &bp_device_key::DeviceIdentity,
        origin: &str,
        ui: SharedDevicesUi,
    ) -> Result<Self> {
        let trusted = match trusted_devices::open_default() {
            Ok(trusted) => trusted,
            Err(error) => {
                show_on(&ui, DevicesEvent::SaveError(format!("{error:#}")));
                return Err(error).context("opening the trusted device list");
            }
        };
        let logs_dir = crate::logging::default_log_dir();
        let upload = match LogUpload::open(&logs_dir) {
            Ok(upload) => Some(upload),
            Err(error) => {
                tracing::warn!(%error, "client log upload is off: the logs directory is unusable");
                None
            }
        };
        Self::with_store_logs(
            identity.duplicate(),
            origin,
            ui,
            trusted,
            Box::new(OsRandomness),
            upload,
        )
    }

    #[cfg(test)]
    pub(crate) fn with_store(
        identity: bp_device_key::DeviceIdentity,
        origin: &str,
        ui: SharedDevicesUi,
        trusted: TrustedDevices,
        random: Box<dyn Randomness>,
    ) -> Result<Self> {
        Self::with_store_logs(identity, origin, ui, trusted, random, None)
    }

    /// As [`HostProtocol::with_store`], with the client log upload receiver (advertised as
    /// `client-logs-v1` in the host's ctl `caps`).
    pub(crate) fn with_store_logs(
        identity: bp_device_key::DeviceIdentity,
        origin: &str,
        ui: SharedDevicesUi,
        trusted: TrustedDevices,
        random: Box<dyn Randomness>,
        upload: Option<LogUpload>,
    ) -> Result<Self> {
        Self::with_store_options(
            identity,
            origin,
            ui,
            trusted,
            random,
            upload,
            ANNOUNCE_MEDIA_AEAD,
        )
    }

    /// As [`HostProtocol::with_store_logs`], choosing whether the host lists `media-aead-v1`.
    pub(crate) fn with_store_options(
        identity: bp_device_key::DeviceIdentity,
        origin: &str,
        ui: SharedDevicesUi,
        trusted: TrustedDevices,
        random: Box<dyn Randomness>,
        upload: Option<LogUpload>,
        announce_media_aead: bool,
    ) -> Result<Self> {
        let pc_id = identity.id();
        let mut pc_caps = vec!["control-aead-v1".to_owned(), "dtls-bind-v1".to_owned()];
        pc_caps.extend(upload.is_some().then(|| CAP_CLIENT_LOGS.to_owned()));
        pc_caps.push(crate::monitor_previews::CAPABILITY.to_owned());
        pc_caps.push(crate::window_list::CAPABILITY.to_owned());
        pc_caps.push(CAP_APPROVAL.to_owned());
        if announce_media_aead {
            pc_caps.push(CAP_MEDIA.to_owned());
        }
        let session = Session::new(
            SessionConfig {
                identity,
                relay_origin: origin.to_owned(),
                pc_caps,
            },
            random,
        )?;
        Ok(Self {
            session,
            pc_id,
            origin: origin.to_owned(),
            gate: access::Gate::restored(&ui, &trusted),
            trusted,
            ui,
            pairing: None,
            peer_pairing: false,
            epoch: None,
            waiting_decision: None,
            first_ctl_seen: false,
            offer_seen: false,
            answer_seen: false,
            dtls_seen: false,
            effects: Vec::new(),
            last_drop_log: None,
            early_hello: None,
            dropped: 0,
            peer_viewer: None,
            joined_at: None,
            park_cause: "none",
            upload,
            viewer_caps: Vec::new(),
        })
    }

    pub fn admit(&self) -> Value {
        admit_message(
            self.trusted
                .devices()
                .iter()
                .map(|device| device.id.clone()),
        )
    }

    /// Kept as an explicit name for the signaling registration call site.
    pub fn admit_message(&self) -> Value {
        self.admit()
    }

    /// Whether the authenticated normal viewer advertised `cap`.
    pub fn viewer_has_cap(&self, cap: &str) -> bool {
        !self.peer_pairing
            && self.gate.admitted()
            && self.session.is_established()
            && self.viewer_caps.iter().any(|known| known == cap)
    }

    /// What the WSS media socket may carry now. Media starts only on the viewer's sealed
    /// `media-control` start, which follows its `caps` in the ordered ctl stream; this still
    /// answers `NotReady` until that `caps` is in, so no unsealed frame can go out first.
    pub fn media_wire(&self) -> MediaWire {
        match (self.session.media_channel(), self.session.e2e_keys()) {
            (Some(ChannelMode::Sealed), Some(keys)) => MediaWire::Sealed(keys),
            (Some(ChannelMode::Plain), _) => MediaWire::Plain,
            _ => MediaWire::NotReady,
        }
    }

    pub fn application_ready(&self) -> bool {
        !self.peer_pairing && self.gate.admitted() && self.session.media_ready()
    }

    /// The exact relay epoch, available only for an authenticated normal viewer. Pairing never
    /// obtains data sockets. Callers must also check `application_ready` before enabling them.
    pub fn viewer_epoch(&self) -> Option<&str> {
        (self.session.is_established() && !self.peer_pairing && self.gate.admitted())
            .then_some(self.epoch.as_deref())
            .flatten()
    }

    /// A new relay event always fences the old producer, including a warm WSS/RTC connection.
    pub fn peer_joined(&mut self, text: &str) -> Result<()> {
        self.expire_pairing(Instant::now());
        // reset_peer below clears the held hello, so take it first.
        let early_hello = self.early_hello.take();
        let peer = match dk_session::parse_peer_joined(text) {
            Ok(peer) => peer,
            Err(error) => {
                self.terminate();
                return Err(error.into());
            }
        };
        // Stop before peer_joined: Session's PeerReset event otherwise describes the *old*
        // session while its state already contains the new peer.
        if self.peer_pairing {
            self.close_pairing(DevicesEvent::PairStopped, "pairing peer replaced");
        }
        self.reset_peer();
        self.park("peer-joined");
        self.log_viewer_arrival(peer.pairing);
        let code = if peer.pairing {
            match self.pairing.as_mut().filter(|window| !window.claimed) {
                Some(window) => {
                    window.claimed = true;
                    tracing::info!("pairing: viewer arrived in the open pairing window");
                    Some(PairingCode::parse(window.code.as_str())?)
                }
                None => {
                    tracing::warn!(
                        window_open = self.pairing.is_some(),
                        "pairing: viewer arrived without an unused pairing window; refused"
                    );
                    self.record_drop("pairing peer without an unused pairing window");
                    self.effects.push(Effect::Send(pair_close_message()));
                    self.effects.push(Effect::Ui(DevicesEvent::PairFailed));
                    return Ok(());
                }
            }
        } else {
            None
        };
        let trusted = self.trusted_snapshot()?;
        self.epoch = Some(peer.media_epoch.clone());
        self.joined_at = Some(Instant::now());
        self.peer_pairing = peer.pairing;
        let events = self.session.peer_joined(peer, trusted, code)?;
        self.consume(events, false)?;
        self.queue_list();
        if let Some((hello, held_at)) = early_hello {
            if held_at.elapsed() <= EARLY_HELLO_WINDOW {
                tracing::info!(
                    held_ms = held_at.elapsed().as_millis() as u64,
                    "auth-hello arrived before peer-joined; handling it now"
                );
                // Same checks as a hello received after the peer-joined.
                self.receive(&hello)?;
            }
        }
        Ok(())
    }

    pub fn peer_left(&mut self) {
        if self.peer_pairing {
            self.close_pairing(DevicesEvent::PairStopped, "pairing peer left");
        } else {
            self.reset_peer();
            self.park("peer-left");
            self.queue_list();
        }
    }

    /// Relay-side brute-force protection closed the code early. It cannot end a normal viewer.
    pub fn pair_closed(&mut self) {
        if self.pairing.is_some() || self.peer_pairing {
            tracing::warn!(
                "pairing: relay dropped the window after too many failed attempts (pair-closed)"
            );
            self.close_pairing(DevicesEvent::PairStopped, "relay closed pairing");
        }
    }

    /// Ends all local access on a signaling failure; never leaves a reusable pairing code.
    pub fn terminate(&mut self) {
        if self.pairing.is_some() || self.peer_pairing {
            log_window_closed("signaling connection ended", self.peer_viewer.as_deref());
        }
        self.pairing = None;
        self.reset_peer();
        self.park("terminate");
        self.queue_list();
    }

    /// Why the last viewer park happened (`peer-joined`, `peer-left`, `terminate`, `revoke`, ...).
    pub fn park_cause(&self) -> &'static str {
        self.park_cause
    }

    fn park(&mut self, cause: &'static str) {
        self.park_cause = cause;
        self.effects.push(Effect::Park);
    }

    /// One line per arriving viewer; a normal viewer arriving under an unclaimed window is the
    /// signature of a key the PC already trusts trying to pair.
    fn log_viewer_arrival(&self, pairing: bool) {
        let window_open = self.pairing.is_some();
        let window_claimed = self.pairing.as_ref().is_some_and(|window| window.claimed);
        tracing::info!(pairing, window_open, window_claimed, "viewer arrived");
        if !pairing && window_open && !window_claimed {
            tracing::warn!(
                "viewer arrived without pairing while a pairing window is open and unclaimed; \
                 a browser that is already trusted would be admitted this way"
            );
        }
    }

    /// Auth/pair/ctl only. Relay-generated controls are handled by Signaling. Endpoint plaintext
    /// and all ws binary frames are dropped, with one debug diagnostic per second at most.
    pub fn receive(&mut self, text: &str) -> Result<Vec<Inbound>> {
        self.expire_pairing(Instant::now());
        if text.len() > MAX_WIRE_BYTES {
            self.record_drop("oversized device-key message");
            self.terminate();
            return Ok(Vec::new());
        }
        let message_type = serde_json::from_str::<Value>(text)
            .ok()
            .and_then(|value| value["type"].as_str().map(str::to_owned));
        if message_type.as_deref() == Some("auth-hello") && self.session.awaiting_peer() {
            tracing::info!("auth-hello before peer-joined; holding it for the peer-joined");
            self.early_hello = Some((text.to_owned(), Instant::now()));
            return Ok(Vec::new());
        }
        let is_ctl = message_type.as_deref() == Some("ctl");
        let established_ctl = is_ctl && self.session.is_established();
        let first_ctl = established_ctl && !self.first_ctl_seen;
        let events = match self.session.on_text(text) {
            Ok(events) => events,
            Err(error) => {
                if self.peer_pairing {
                    tracing::warn!(
                        %error,
                        viewer = self.peer_viewer.as_deref().unwrap_or("unknown"),
                        "pairing: viewer message could not be processed; pairing ended"
                    );
                } else {
                    tracing::warn!(
                        %error,
                        viewer = self.peer_viewer.as_deref().unwrap_or("unknown"),
                        "viewer message could not be processed; ending the viewer"
                    );
                }
                self.terminate();
                return Err(error.into());
            }
        };
        if let Some(id) = self.session.claimed_viewer_id() {
            if self.peer_viewer.as_deref() != Some(id) {
                self.peer_viewer = Some(id.to_owned());
            }
        }
        let incoming = self.consume(events, first_ctl)?;
        if established_ctl {
            self.first_ctl_seen = true;
        }
        Ok(incoming)
    }

    pub fn drop_plaintext(&mut self) {
        self.record_drop("plaintext binary on signaling socket");
    }

    /// Returns no envelope while no normal authenticated session exists. SDP and ICE may flow
    /// before DTLS binding; clipboard, cursor, file and application traffic wait for the bind.
    pub fn seal_text(&mut self, text: &str) -> Result<Option<Value>> {
        if !self.session.is_established() || self.peer_pairing {
            return Ok(None);
        }
        let value: Value = serde_json::from_str(text).context("serializing an endpoint message")?;
        let kind = value["type"]
            .as_str()
            .context("endpoint message has no type")?;
        if !self.application_ready()
            && !matches!(
                kind,
                "answer" | "ice" | "caps" | "error" | "ping" | "pong" | "approval"
            )
        {
            return Ok(None);
        }
        match self.session.seal_text(kind, text) {
            Ok(envelope) => Ok(Some(serde_json::from_str(&envelope)?)),
            Err(error) => {
                self.terminate();
                Err(error.into())
            }
        }
    }

    pub fn seal_cursor(&mut self, bytes: &[u8]) -> Result<Option<Value>> {
        if !self.application_ready() {
            return Ok(None);
        }
        match self.session.seal_binary("cursor", bytes) {
            Ok(envelope) => Ok(Some(serde_json::from_str(&envelope)?)),
            Err(error) => {
                self.terminate();
                Err(error.into())
            }
        }
    }

    /// Called before sealing the answer so auth-bind signs the exact SDP fingerprints sent.
    pub fn local_answer(&mut self, sdp: &str) -> Result<bool> {
        if !self.session.is_established() || !self.offer_seen || self.answer_seen {
            return Ok(false);
        }
        match self.session.webrtc_answer(sdp) {
            Ok(events) => {
                // A non-empty result is the dtls-bind-required error and the end of the session.
                if !events.is_empty() {
                    self.consume(events, false)?;
                    return Ok(false);
                }
            }
            Err(error) => {
                self.terminate();
                return Err(error.into());
            }
        }
        self.answer_seen = true;
        Ok(true)
    }

    /// ICE can reconnect on the same DTLS peer. Send auth-bind exactly once per handshake.
    pub fn dtls_connected(&mut self) -> Result<()> {
        if self.dtls_seen || !self.session.is_established() || !self.offer_seen {
            return Ok(());
        }
        let events = match self.session.dtls_connected() {
            Ok(events) => events,
            Err(error) => {
                self.terminate();
                return Err(error.into());
            }
        };
        self.dtls_seen = true;
        self.consume(events, false)?;
        Ok(())
    }

    /// Bounded UI drain. No UI mutex is held during disk or cryptographic work.
    pub fn poll(&mut self) -> Result<()> {
        let now = Instant::now();
        self.expire_pairing(now);
        self.access_poll(now);
        let commands: Vec<_> = self
            .ui
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .commands
            .try_iter()
            .take(MAX_COMMANDS_PER_POLL)
            .collect();
        for command in commands {
            self.command(command, now)?;
        }
        self.drain_upload();
        Ok(())
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn show(&self, event: DevicesEvent) {
        show_on(&self.ui, event);
    }

    fn trusted_snapshot(&self) -> Result<Vec<Trusted>> {
        self.trusted
            .devices()
            .iter()
            .map(|device| {
                Ok(Trusted {
                    id: bp_device_key::DeviceId::parse(&device.id)?,
                    public: URL_SAFE_NO_PAD
                        .decode(&device.public)?
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("trusted public key is not 32 bytes"))?,
                })
            })
            .collect()
    }

    /// A viewer `media-control` start for WSS protocol 4 with this session's epoch.
    fn is_wss_start(&self, json: &str) -> bool {
        let Ok(value) = serde_json::from_str::<Value>(json) else {
            return false;
        };
        value["action"] == "start"
            && value["protocol"].as_u64() == Some(4)
            && value["epoch"].as_str().is_some()
            && value["epoch"].as_str() == self.epoch.as_deref()
    }

    fn reset_peer(&mut self) {
        if let Some(joined) = self.joined_at.take() {
            tracing::info!(
                authenticated = self.session.is_established(),
                ms_since_join = joined.elapsed().as_millis() as u64,
                "viewer left"
            );
        }
        if let Some(upload) = self.upload.as_mut() {
            upload.stop();
        }
        self.session.stop(End::Stopped("viewer reset"));
        self.access_reset(Instant::now());
        self.early_hello = None;
        self.epoch = None;
        self.peer_pairing = false;
        self.waiting_decision = None;
        self.first_ctl_seen = false;
        self.offer_seen = false;
        self.answer_seen = false;
        self.dtls_seen = false;
        self.peer_viewer = None;
    }

    fn close_pairing(&mut self, ui: DevicesEvent, reason: &'static str) {
        log_window_closed(reason, self.peer_viewer.as_deref());
        self.pairing = None;
        self.effects.push(Effect::Send(pair_close_message()));
        if self.peer_pairing {
            self.session.stop(End::Stopped(reason));
            self.reset_peer();
            self.park(reason);
        }
        self.effects.push(Effect::Ui(ui));
        self.queue_list();
    }

    fn expire_pairing(&mut self, now: Instant) {
        if self
            .pairing
            .as_ref()
            .is_some_and(|window| now >= window.deadline)
        {
            self.close_pairing(DevicesEvent::PairExpired, "pairing expired");
        }
    }

    fn start_pairing(&mut self, code: PairingCode, now: Instant, wall_now: SystemTime) {
        if self.pairing.is_some() || self.peer_pairing {
            self.close_pairing(DevicesEvent::PairStopped, "pairing restarted");
        }
        let event = DevicesEvent::PairWaiting {
            code_display: code.display().to_string(),
            qr_uri: pair_qr_uri(&self.origin, &self.pc_id.to_string(), code.as_str()),
            pc_id: self.pc_id.to_string(),
            expires_at: wall_now + crate::test_hooks::pair_window(PAIR_WINDOW),
        };
        self.effects
            .push(Effect::Send(pair_open_message(&code, &self.pc_id)));
        self.pairing = Some(PairWindow {
            code,
            deadline: now + crate::test_hooks::pair_window(PAIR_WINDOW),
            claimed: false,
        });
        tracing::info!(
            expires_in_s = crate::test_hooks::pair_window(PAIR_WINDOW).as_secs(),
            "pairing: window opened by the owner"
        );
        self.effects.push(Effect::Ui(event));
    }

    fn command(&mut self, command: DevicesCommand, now: Instant) -> Result<()> {
        match command {
            DevicesCommand::Open => self.queue_list(),
            DevicesCommand::StartPairing => {
                let code = PairingCode::generate()?;
                self.start_pairing(code, now, SystemTime::now());
            }
            DevicesCommand::CancelPairing => {
                if self.pairing.is_some() || self.peer_pairing {
                    self.close_pairing(DevicesEvent::PairStopped, "pairing cancelled");
                }
            }
            // A decision counts only for the request the window was showing: a click that
            // arrives after that request ended, or names another device, is ignored.
            DevicesCommand::Allow(id) if self.waiting_decision.as_deref() == Some(id.as_str()) => {
                tracing::info!(viewer = %id, "pairing: owner allowed the viewer");
                let events = self.session.allow()?;
                self.waiting_decision = None;
                self.consume(events, false)?;
            }
            DevicesCommand::Deny(id) if self.waiting_decision.as_deref() == Some(id.as_str()) => {
                tracing::info!(viewer = %id, "pairing: owner denied the viewer");
                let events = self.session.deny()?;
                self.waiting_decision = None;
                self.consume(events, false)?;
            }
            DevicesCommand::Allow(id) | DevicesCommand::Deny(id) => {
                tracing::info!(
                    device = %id,
                    pending = ?self.waiting_decision,
                    "ignored a pairing decision for a request that is not pending"
                );
                self.record_drop("stale pairing decision");
            }
            DevicesCommand::SetAccess(id, access) => {
                self.gate.forget_resume_of(&id);
                match self.trusted.set_access(&id, access) {
                    Ok(_) => {
                        tracing::info!(device = %id, access = access.as_str(), "access setting changed")
                    }
                    Err(error) => self.save_error(error),
                }
                self.queue_list();
            }
            DevicesCommand::AccessAllow(id) => self.access_allow(&id),
            DevicesCommand::AccessDeny(id) => self.access_deny(&id, now),
            DevicesCommand::Revoke(id) => {
                let connected = self.session.viewer().is_some_and(|viewer| viewer.id == id);
                match self.trusted.revoke(&id) {
                    Ok(true) => {
                        self.gate.forget_resume_of(&id);
                        // Persistence commits before either the live gate or relay admit changes.
                        // An in-flight handshake holds a trust snapshot. Invalidate it too,
                        // so auth-finish cannot establish a key revoked after auth-hello.
                        if self.peer_pairing {
                            self.close_pairing(
                                DevicesEvent::PairStopped,
                                "pairing cancelled by revoke",
                            );
                        } else if connected || !self.session.is_established() {
                            self.reset_peer();
                            self.park("revoke");
                        }
                        self.effects.push(Effect::Send(self.admit()));
                        self.queue_list();
                    }
                    Ok(false) => self.queue_list(),
                    Err(error) => self.save_error(error),
                }
            }
        }
        Ok(())
    }

    fn consume(&mut self, events: Vec<Event>, first_ctl: bool) -> Result<Vec<Inbound>> {
        let mut incoming = Vec::new();
        for event in events {
            match event {
                Event::Send(text) => self
                    .effects
                    .push(Effect::Send(serde_json::from_str(&text)?)),
                Event::Established(viewer) => {
                    match self.trusted.touch(&viewer.id, SystemTime::now()) {
                        Ok(true) => self.effects.push(Effect::Send(self.admit())),
                        Ok(false) => {}
                        Err(error) => self.save_error(error),
                    }
                    self.queue_list();
                    self.viewer_caps = viewer.caps.clone();
                    // The device id comes from the authenticated session, never from a message.
                    // Whether anything may start is decided here (see `access`).
                    if !self.peer_pairing {
                        self.admission_established(&viewer, Instant::now());
                    }
                }
                Event::PairRequest(request) => {
                    tracing::info!(
                        viewer = %request.viewer_id,
                        "pairing: viewer proof verified; waiting for the owner's decision"
                    );
                    self.waiting_decision = Some(request.viewer_id.clone());
                    let name = self
                        .trusted
                        .get(&request.viewer_id)
                        .map(|device| device.name.clone())
                        .unwrap_or_else(|| UNNAMED_DEVICE.into());
                    self.effects.push(Effect::Ui(DevicesEvent::PairRequest {
                        id: request.viewer_id,
                        name,
                        sas_display: request.sas_display,
                    }));
                }
                Event::PairAllowed(viewer) => {
                    let saved = self.trusted.add(
                        &viewer.id,
                        &URL_SAFE_NO_PAD.encode(viewer.public),
                        UNNAMED_DEVICE,
                        SystemTime::now(),
                    );
                    match &saved {
                        Ok(_) => {
                            tracing::info!(viewer = %viewer.id, "pairing: trusted device saved")
                        }
                        Err(error) => tracing::warn!(
                            viewer = %viewer.id,
                            error = %format!("{error:#}"),
                            "pairing: saving the trusted device failed"
                        ),
                    }
                    // The durable add must happen before pair_saved can emit pair-done.
                    let events = self.session.pair_saved(saved.is_ok())?;
                    self.consume(events, false)?;
                    match saved {
                        Ok(device) => self.effects.push(Effect::Ui(DevicesEvent::PairDone {
                            id: device.id,
                            name: device.name,
                        })),
                        Err(error) => self.save_error(error),
                    }
                }
                Event::Message { kind, json } => {
                    if kind == "ping" {
                        if let Some(envelope) = self.seal_text(r#"{"type":"pong"}"#)? {
                            self.effects.push(Effect::Send(envelope));
                        }
                        continue;
                    }
                    if kind == "pong" {
                        continue;
                    }
                    if kind == "bye" {
                        // Leaving on purpose: a later connection asks again.
                        self.gate.forget_resume();
                        self.end_peer(End::Stopped("viewer bye"));
                        incoming.clear();
                        continue;
                    }
                    if kind == "caps" {
                        if first_ctl {
                            tracing::info!(
                                media_sealed = matches!(self.media_wire(), MediaWire::Sealed(_)),
                                "relay media encryption for this session"
                            );
                        }
                        // A waiting device's caps (name, capabilities) apply only once admitted.
                        if first_ctl {
                            self.access_first_caps(&json, Instant::now());
                            if self.session.is_ended() {
                                incoming.clear();
                            }
                        } else if self.gate.admitted() {
                            self.note_viewer_caps(&json);
                        }
                        continue;
                    }
                    // Until the owner allowed the connection nothing else gets through, on any
                    // transport: no offer, ice, media start, clipboard, file or log message.
                    if !self.gate.admitted() {
                        self.record_drop("endpoint message before the connection was allowed");
                        continue;
                    }
                    // Client log and feedback upload: valid for any authenticated viewer once the
                    // capability is on, whatever the transport latch (they never touch media or input).
                    if log_upload::is_upload_kind(&kind) {
                        self.upload_message(&kind, &json);
                        continue;
                    }
                    // Decision 24 (see dk_session::Mode): a WSS media start for protocol 4 and this
                    // session's epoch latches WSS, from Unset or after WebRTC (the fallback).
                    if kind == "media-control" && self.is_wss_start(&json) {
                        self.session.latch_wss()?;
                        incoming.push(Inbound::Json(json));
                        continue;
                    }
                    if kind == "offer" {
                        // Clients send at most one offer per /ws, so a second one is dropped today.
                        // The session's clear-binds rule covers the first offer and any future
                        // accepted re-offer.
                        if self.offer_seen {
                            self.record_drop("repeated offer in one device-key session");
                            continue;
                        }
                        let value: Value = serde_json::from_str(&json)?;
                        let Some(sdp) = value["sdp"].as_str() else {
                            self.end_peer(End::Protocol("offer without an SDP"));
                            continue;
                        };
                        match self.session.webrtc_offer(sdp) {
                            Ok(events) => {
                                self.consume(events, false)?;
                                if self.session.is_established() {
                                    self.offer_seen = true;
                                    incoming.push(Inbound::Json(json));
                                }
                            }
                            Err(error) => {
                                tracing::warn!(
                                    %error,
                                    viewer = self.peer_viewer.as_deref().unwrap_or("unknown"),
                                    "viewer sent an unusable WebRTC offer; ending the viewer"
                                );
                                self.end_peer(End::Protocol("invalid WebRTC offer"))
                            }
                        }
                    } else if self.application_ready() || kind == "ice" {
                        incoming.push(Inbound::Json(json));
                    } else {
                        self.record_drop(
                            "endpoint message before the transport latch or the DTLS bind",
                        );
                    }
                }
                Event::Input(bytes) => {
                    if self.application_ready() {
                        incoming.push(Inbound::Input(bytes));
                    } else {
                        self.record_drop("input before the transport latch or the DTLS bind");
                    }
                }
                Event::Bound => self.effects.push(Effect::Bound),
                Event::Ignored(reason) => self.record_drop(reason),
                Event::Ended(reason) => {
                    self.ended(reason);
                    incoming.clear();
                }
            }
        }
        Ok(incoming)
    }

    fn end_peer(&mut self, reason: End) {
        self.session.stop(reason);
        self.ended(reason);
    }

    fn ended(&mut self, reason: End) {
        match reason {
            End::Protocol(reason) | End::Auth(reason) | End::Ctl(reason) | End::Refused(reason) => {
                self.record_drop(reason)
            }
            End::DtlsBindRequired => {
                self.record_drop("DTLS bind impossible: no dtls-bind-v1 or no sha-256 fingerprint")
            }
            End::PairCodeMismatch => self.record_drop("pair proof verification failed"),
            _ => {}
        }
        let pairing = self.peer_pairing;
        if pairing {
            log_pairing_end(reason, self.peer_viewer.as_deref());
        } else {
            // Rejected viewers used to leave only a rate-limited debug line.
            let viewer = self.peer_viewer.as_deref().unwrap_or("unknown");
            match reason {
                End::Protocol(check) => {
                    tracing::warn!(viewer, check, "viewer rejected: protocol error")
                }
                End::Auth(check) => {
                    tracing::warn!(
                        viewer,
                        check,
                        "viewer rejected: handshake verification failed"
                    )
                }
                End::Refused(check) => {
                    tracing::warn!(viewer, check, "viewer rejected: auth-hello refused")
                }
                End::Ctl(check) => {
                    tracing::warn!(viewer, check, "viewer rejected: control channel error")
                }
                End::DtlsBindRequired => {
                    tracing::warn!(viewer, "viewer rejected: DTLS bind impossible")
                }
                _ => {}
            }
        }
        self.reset_peer();
        if pairing {
            self.pairing = None;
            if reason == End::PairFinished {
                self.effects.push(Effect::Send(self.admit()));
            }
            self.effects.push(Effect::Send(pair_close_message()));
            match reason {
                End::PairFinished => {}
                End::PairDenied => self.effects.push(Effect::Ui(DevicesEvent::PairDenied)),
                _ => self.effects.push(Effect::Ui(DevicesEvent::PairFailed)),
            }
        }
        self.park(end_cause(reason));
        self.queue_list();
    }

    fn update_name(&mut self, text: &str) {
        let Some(id) = self.session.viewer().map(|viewer| viewer.id.clone()) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let Some(name) = value["name"].as_str() else {
            return;
        };
        // TrustedDevices owns sanitisation (control stripping, trimming and 64-character cap)
        // and commits before replacing its in-memory value.
        match self.trusted.update_name(&id, name) {
            Ok(true) => {
                self.effects.push(Effect::Send(self.admit()));
                self.queue_list();
            }
            Ok(false) => self.queue_list(),
            Err(error) => self.save_error(error),
        }
    }

    fn queue_list(&mut self) {
        let current = self.session.viewer().map(|viewer| viewer.id.as_str());
        self.effects.push(Effect::Ui(DevicesEvent::List(
            self.trusted
                .devices()
                .iter()
                .map(|device| DeviceRow {
                    id: device.id.clone(),
                    name: device.name.clone(),
                    last_seen: Some(device.last_seen.clone()),
                    connected: current == Some(device.id.as_str()) && self.gate.admitted(),
                    access: device.access,
                })
                .collect(),
        )));
    }

    fn save_error(&mut self, error: anyhow::Error) {
        self.effects
            .push(Effect::Ui(DevicesEvent::SaveError(format!("{error:#}"))));
    }

    fn record_drop(&mut self, reason: &'static str) {
        self.dropped = self.dropped.saturating_add(1);
        let now = Instant::now();
        if self
            .last_drop_log
            .is_none_or(|last| now.duration_since(last) >= DROP_LOG_INTERVAL)
        {
            tracing::debug!(
                reason,
                dropped = self.dropped,
                "device-key messages dropped"
            );
            self.last_drop_log = Some(now);
            self.dropped = 0;
        }
    }
}

/// The outcome of a pairing session as fixed, secret-free labels: how it ended or which check
/// failed. Every reason inside `End` is a static string written in dk_session, never wire data.
fn pairing_outcome(reason: End) -> (bool, &'static str, &'static str) {
    match reason {
        End::PairFinished => (true, "paired", ""),
        End::PairDenied => (true, "denied by the owner", ""),
        End::PairSaveFailed => (false, "trusted list save failed", ""),
        End::PairCodeMismatch => (false, "pair proof verification failed", "code mismatch"),
        End::Auth(check) => (false, "handshake verification failed", check),
        End::Protocol(check) => (false, "viewer protocol error", check),
        End::Refused(check) => (false, "auth-hello refused", check),
        End::Ctl(check) => (false, "control channel error", check),
        End::DtlsBindRequired => (false, "DTLS bind impossible", ""),
        End::Stopped(why) => (true, "stopped", why),
        End::PeerReset => (true, "replaced by a new viewer", ""),
    }
}

fn log_pairing_end(reason: End, viewer: Option<&str>) {
    let (expected, outcome, check) = pairing_outcome(reason);
    let viewer = viewer.unwrap_or("unknown");
    if expected {
        tracing::info!(viewer, outcome, check, "pairing: ended");
    } else {
        tracing::warn!(viewer, outcome, check, "pairing: failed");
    }
}

fn log_window_closed(reason: &'static str, viewer: Option<&str>) {
    tracing::info!(
        reason,
        viewer = viewer.unwrap_or("none"),
        "pairing: window closed"
    );
}

fn show_on(ui: &SharedDevicesUi, event: DevicesEvent) {
    let sender = ui
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .events
        .clone();
    let _ = sender.send(event);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bp_device_key::phase2::{CtlOpener, CtlSealer};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    pub(super) const ORIGIN: &str = "https://example.test";
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    pub(super) struct Scratch(PathBuf);
    impl Scratch {
        pub(super) fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "bubbleplay-dk-host-{}-{}",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
            // Fail on a stale test directory rather than using its contents as trust.
            std::fs::create_dir(&path).expect("fresh test directory");
            Self(path)
        }
        pub(super) fn list(&self) -> PathBuf {
            self.0.join("trusted.json")
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(super) fn fixture() -> Value {
        serde_json::from_str(include_str!("../../fixtures/device-keys-contract.json")).unwrap()
    }
    pub(super) fn string(value: &Value) -> &str {
        value.as_str().expect("fixture string")
    }
    pub(super) fn hex32(value: &Value) -> [u8; 32] {
        let text = string(value);
        std::array::from_fn(|index| {
            u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).unwrap()
        })
    }
    pub(super) fn b64_32(value: &Value) -> [u8; 32] {
        URL_SAFE_NO_PAD
            .decode(string(value))
            .unwrap()
            .try_into()
            .unwrap()
    }
    pub(super) struct FixtureRandom;
    impl Randomness for FixtureRandom {
        fn nonce(&mut self) -> std::result::Result<[u8; 32], dk_session::SessionError> {
            Ok(b64_32(&fixture()["handshake"]["pc"]["nonce"]))
        }
        fn ephemeral(&mut self) -> std::result::Result<[u8; 32], dk_session::SessionError> {
            Ok(hex32(&fixture()["handshake"]["pc"]["ephemeralPrivateHex"]))
        }
    }
    pub(super) fn controller(
        path: &Path,
        paired: bool,
    ) -> (HostProtocol, crate::devices_ui_api::UiEnds) {
        controller_at(path, paired, SystemTime::now(), false)
    }
    /// A host that lists `media-aead-v1` in its caps.
    pub(super) fn controller_with_media_cap(
        path: &Path,
    ) -> (HostProtocol, crate::devices_ui_api::UiEnds) {
        controller_at(path, true, SystemTime::now(), true)
    }
    fn controller_at(
        path: &Path,
        paired: bool,
        last_seen: SystemTime,
        announce_media_aead: bool,
    ) -> (HostProtocol, crate::devices_ui_api::UiEnds) {
        let f = fixture();
        let viewer = &f["handshake"]["viewer"];
        let mut trusted = trusted_devices::load(path).unwrap();
        if paired {
            trusted
                .add(
                    string(&viewer["id"]),
                    string(&viewer["public"]),
                    "Old name",
                    last_seen,
                )
                .unwrap();
        }
        let (host, ui) = crate::devices_ui_api::channel();
        let host = HostProtocol::with_store_options(
            bp_device_key::DeviceIdentity::from_seed(&hex32(&f["handshake"]["pc"]["seedHex"])),
            ORIGIN,
            Arc::new(Mutex::new(host)),
            trusted,
            Box::new(FixtureRandom),
            None,
            announce_media_aead,
        )
        .unwrap();
        (host, ui)
    }
    pub(super) fn joined(pairing: bool) -> String {
        json!({"type":"peer-joined", "mediaEpoch":fixture()["handshake"]["sessionEpoch"], "pairing":pairing}).to_string()
    }
    #[test]
    fn auth_hello_before_peer_joined_is_held_and_handled_after_it() {
        let f = fixture();
        let hello = f["handshake"]["messages"]["authHello"].to_string();
        let finish = f["handshake"]["messages"]["authFinish"].to_string();
        let scratch = Scratch::new();
        let (mut host, _ui) = controller(&scratch.list(), true);
        // The hello comes first: nothing happens yet, and it is not a failure.
        assert!(host.receive(&hello).unwrap().is_empty());
        assert!(host.session.awaiting_peer());
        // The peer-joined arrives; the held hello is verified as usual (auth-host goes out).
        host.peer_joined(&joined(false)).unwrap();
        assert!(!host.session.awaiting_peer());
        assert!(host
            .take_effects()
            .iter()
            .any(|effect| matches!(effect, Effect::Send(v) if v["type"] == "auth-host")));
        host.receive(&finish).unwrap();
        assert!(host.viewer_epoch().is_some());
    }

    #[test]
    fn stale_early_hello_is_dropped_not_replayed() {
        let f = fixture();
        let hello = f["handshake"]["messages"]["authHello"].to_string();
        let scratch = Scratch::new();
        let (mut host, _ui) = controller(&scratch.list(), true);
        host.receive(&hello).unwrap();
        host.early_hello.as_mut().unwrap().1 = Instant::now() - EARLY_HELLO_WINDOW * 2;
        host.peer_joined(&joined(false)).unwrap();
        assert!(!host
            .take_effects()
            .iter()
            .any(|effect| matches!(effect, Effect::Send(v) if v["type"] == "auth-host")));
    }

    /// The device-key handshake only: the transport mode is still unset.
    pub(super) fn handshake(host: &mut HostProtocol) {
        let f = fixture();
        host.peer_joined(&joined(false)).unwrap();
        host.receive(&f["handshake"]["messages"]["authHello"].to_string())
            .unwrap();
        host.receive(&f["handshake"]["messages"]["authFinish"].to_string())
            .unwrap();
        assert!(host.viewer_epoch().is_some());
        assert!(!host.application_ready());
    }
    /// The handshake plus a WSS latch, so application traffic flows.
    pub(super) fn establish(host: &mut HostProtocol) {
        handshake(host);
        host.session.latch_wss().unwrap();
        assert!(host.application_ready());
    }
    pub(super) fn wss_start(epoch: &Value, protocol: u64) -> Value {
        json!({"type":"media-control","action":"start","protocol":protocol,"epoch":epoch})
    }
    pub(super) fn webrtc_offer_and_binds(host: &mut HostProtocol, viewer: &mut CtlSealer) {
        let f = fixture();
        let offer = format!(
            "v=0\r\na=fingerprint:{}\r\n",
            string(&f["handshake"]["dtls"]["viewer"]["localFingerprint"])
        );
        assert_eq!(
            host.receive(&ctl_json(viewer, json!({"type":"offer","sdp":offer})))
                .unwrap()
                .len(),
            1
        );
        assert!(!host.application_ready());
        let answer = format!(
            "v=0\r\na=fingerprint:{}\r\n",
            string(&f["handshake"]["dtls"]["pc"]["localFingerprint"])
        );
        assert!(host.local_answer(&answer).unwrap());
        host.dtls_connected().unwrap();
        assert!(!host.application_ready());
        host.receive(&f["handshake"]["messages"]["authBind"].to_string())
            .unwrap();
        assert!(host.application_ready());
    }

    #[test]
    fn input_and_application_ctl_before_the_mode_latch_are_dropped() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), true);
        handshake(&mut host);
        host.take_effects();
        let mut viewer = viewer_sealer();
        assert!(host
            .receive(&ctl(&mut viewer, "input", &[13, 0]))
            .unwrap()
            .is_empty());
        for kind in ["clipboard", "file-offer"] {
            assert!(host
                .receive(&ctl_json(&mut viewer, json!({"type":kind})))
                .unwrap()
                .is_empty());
        }
        // Dropped, not fatal: the viewer stays connected but not live.
        assert!(host.viewer_epoch().is_some());
        assert!(!host.application_ready());
        assert!(!host
            .take_effects()
            .iter()
            .any(|effect| matches!(effect, Effect::Park)));
    }

    #[test]
    fn input_flows_after_both_webrtc_binds() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), true);
        handshake(&mut host);
        host.take_effects();
        let mut viewer = viewer_sealer();
        webrtc_offer_and_binds(&mut host, &mut viewer);
        assert_eq!(host.session.mode(), Some(dk_session::Mode::WebRtc));
        assert!(matches!(
            host.receive(&ctl(&mut viewer, "input", &[13, 0]))
                .unwrap()
                .as_slice(),
            [Inbound::Input(_)]
        ));
    }

    #[test]
    fn wss_start_relatches_after_webrtc_and_input_flows_without_binds() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), true);
        handshake(&mut host);
        host.take_effects();
        let f = fixture();
        let mut viewer = viewer_sealer();
        webrtc_offer_and_binds(&mut host, &mut viewer);
        let start = wss_start(&f["handshake"]["sessionEpoch"], 4);
        assert!(matches!(
            host.receive(&ctl_json(&mut viewer, start))
                .unwrap()
                .as_slice(),
            [Inbound::Json(_)]
        ));
        assert_eq!(host.session.mode(), Some(dk_session::Mode::Wss));
        assert!(host.application_ready());
        assert!(matches!(
            host.receive(&ctl(&mut viewer, "input", &[13, 0]))
                .unwrap()
                .as_slice(),
            [Inbound::Input(_)]
        ));
        // The host still drops a second offer in the same device-key session.
        let offer = format!(
            "v=0\r\na=fingerprint:{}\r\n",
            string(&f["handshake"]["dtls"]["viewer"]["localFingerprint"])
        );
        assert!(host
            .receive(&ctl_json(&mut viewer, json!({"type":"offer","sdp":offer})))
            .unwrap()
            .is_empty());
        assert_eq!(host.session.mode(), Some(dk_session::Mode::Wss));
    }

    #[test]
    fn wss_start_from_unset_latches_only_with_protocol_4_and_this_epoch() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), true);
        handshake(&mut host);
        host.take_effects();
        let f = fixture();
        let mut viewer = viewer_sealer();
        for start in [
            wss_start(&json!("not-this-epoch"), 4),
            wss_start(&f["handshake"]["sessionEpoch"], 3),
            json!({"type":"media-control","action":"start","protocol":4}),
            json!({"type":"media-control","action":"stop","protocol":4,"epoch":f["handshake"]["sessionEpoch"]}),
        ] {
            assert!(host
                .receive(&ctl_json(&mut viewer, start))
                .unwrap()
                .is_empty());
            assert_eq!(host.session.mode(), Some(dk_session::Mode::Unset));
            assert!(!host.application_ready());
        }
        let start = wss_start(&f["handshake"]["sessionEpoch"], 4);
        assert!(matches!(
            host.receive(&ctl_json(&mut viewer, start))
                .unwrap()
                .as_slice(),
            [Inbound::Json(_)]
        ));
        assert_eq!(host.session.mode(), Some(dk_session::Mode::Wss));
        assert!(host.application_ready());
    }
    fn begin_pair(host: &mut HostProtocol) {
        let f = fixture();
        host.start_pairing(
            PairingCode::parse(string(&f["phase2"]["pairing"]["code"])).unwrap(),
            Instant::now(),
            SystemTime::now(),
        );
        host.peer_joined(&joined(true)).unwrap();
        host.receive(&f["phase2"]["pairing"]["messages"]["authHello"].to_string())
            .unwrap();
        host.receive(&f["handshake"]["messages"]["authFinish"].to_string())
            .unwrap();
        assert!(!host.application_ready());
        assert!(host.viewer_epoch().is_none());
    }
    /// Runs pairing up to the PC-side decision and returns the pending request's device ID.
    fn request_pair(host: &mut HostProtocol) -> String {
        begin_pair(host);
        host.receive(&fixture()["phase2"]["pairing"]["messages"]["pairProofViewer"].to_string())
            .unwrap();
        assert!(!host.application_ready());
        host.waiting_decision.clone().expect("pending pair request")
    }
    pub(super) fn sent(effects: &[Effect]) -> Vec<Value> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Send(value) => Some(value.clone()),
                _ => None,
            })
            .collect()
    }
    pub(super) fn viewer_sealer() -> CtlSealer {
        CtlSealer::new(&hex32(
            &fixture()["handshake"]["controlKeys"]["viewerToPcHex"],
        ))
    }
    pub(super) fn ctl(sealer: &mut CtlSealer, kind: &str, bytes: &[u8]) -> String {
        let (seq, data) = sealer.seal(kind, bytes).unwrap();
        json!({"type":"ctl", "kind":kind, "seq":seq, "data":URL_SAFE_NO_PAD.encode(data)})
            .to_string()
    }
    pub(super) fn ctl_json(sealer: &mut CtlSealer, value: Value) -> String {
        ctl(sealer, string(&value["type"]), value.to_string().as_bytes())
    }

    #[test]
    fn relay_commands_match_the_shared_fixture() {
        let f = fixture();
        let pair = &f["phase2"]["pairing"];
        let pc = bp_device_key::DeviceId::parse(string(&pair["pcId"])).unwrap();
        let code = PairingCode::parse(string(&pair["code"])).unwrap();
        assert_eq!(pair_open_message(&code, &pc), pair["messages"]["pairOpen"]);
        assert_eq!(pair_close_message(), pair["messages"]["pairClose"]);
        assert_eq!(
            admit_message([string(&f["handshake"]["viewer"]["id"]).to_owned()]),
            f["phase2"]["admit"]
        );
    }

    #[test]
    fn allow_commits_trust_before_pair_done_admit_and_close() {
        let scratch = Scratch::new();
        let (mut host, ui) = controller(&scratch.list(), false);
        let id = request_pair(&mut host);
        let request_effects = host.take_effects();
        assert!(request_effects.iter().any(|effect| matches!(effect, Effect::Ui(DevicesEvent::PairRequest { sas_display, .. }) if sas_display == "830 687")));
        ui.commands.send(DevicesCommand::Allow(id)).unwrap();
        host.poll().unwrap();
        // The real persisted DPAPI file is readable before any queued wire effect is delivered.
        let saved = trusted_devices::load(scratch.list()).unwrap();
        assert_eq!(saved.devices().len(), 1);
        assert_eq!(saved.devices()[0].name, UNNAMED_DEVICE);
        let effects = host.take_effects();
        let messages = sent(&effects);
        assert_eq!(
            messages,
            vec![
                fixture()["phase2"]["pairing"]["messages"]["pairDone"].clone(),
                fixture()["phase2"]["admit"].clone(),
                pair_close_message()
            ]
        );
        assert!(effects
            .iter()
            .any(|effect| matches!(effect, Effect::Ui(DevicesEvent::PairDone { .. }))));
        assert!(!host.application_ready());
        assert!(host.pairing.is_none());
        assert!(host.viewer_epoch().is_none());
        // Pair-done never promotes a pairing socket into an endpoint channel.
        assert!(host
            .receive(r#"{"type":"media-control","action":"start"}"#)
            .unwrap()
            .is_empty());
        assert!(host.seal_cursor(&[128, 0]).unwrap().is_none());
    }

    #[test]
    fn failed_pair_save_never_admits_or_sends_success() {
        let scratch = Scratch::new();
        let path = scratch.0.join("blocked").join("trusted.json");
        let (mut host, ui) = controller(&path, false);
        std::fs::write(scratch.0.join("blocked"), b"not a directory").unwrap();
        let id = request_pair(&mut host);
        host.take_effects();
        ui.commands.send(DevicesCommand::Allow(id)).unwrap();
        host.poll().unwrap();
        let effects = host.take_effects();
        assert_eq!(
            sent(&effects),
            vec![json!({"type":"pair-denied"}), pair_close_message()]
        );
        assert!(host.trusted.devices().is_empty());
        assert!(effects
            .iter()
            .any(|effect| matches!(effect, Effect::Ui(DevicesEvent::SaveError(_)))));
        assert!(!effects
            .iter()
            .any(|effect| matches!(effect, Effect::Ui(DevicesEvent::PairDone { .. }))));
        assert!(!host.application_ready());
    }

    #[test]
    fn wrong_code_shows_no_number_consumes_the_window_and_parks() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), false);
        begin_pair(&mut host);
        host.take_effects();
        let f = fixture();
        let wrong =
            json!({"type":"pair-proof", "mac":f["phase2"]["pairing"]["wrongCodeViewerMac"]});
        host.receive(&wrong.to_string()).unwrap();
        let effects = host.take_effects();
        assert_eq!(sent(&effects), vec![pair_close_message()]);
        assert!(effects.iter().any(|effect| matches!(effect, Effect::Park)));
        assert!(effects
            .iter()
            .any(|effect| matches!(effect, Effect::Ui(DevicesEvent::PairFailed))));
        assert!(!effects
            .iter()
            .any(|effect| matches!(effect, Effect::Ui(DevicesEvent::PairRequest { .. }))));
        assert!(host.pairing.is_none());
        assert!(host.trusted.devices().is_empty());
        // An unsolicited second pairing peer cannot reuse the consumed code.
        host.peer_joined(&joined(true)).unwrap();
        assert!(host
            .receive(&f["phase2"]["pairing"]["messages"]["authHello"].to_string())
            .unwrap()
            .is_empty());
        assert!(!sent(&host.take_effects())
            .iter()
            .any(|message| message["type"] == "auth-host"));
    }

    #[test]
    fn expiry_beats_a_queued_allow_and_cancel_preserves_a_normal_viewer() {
        let scratch = Scratch::new();
        let (mut host, ui) = controller(&scratch.list(), false);
        let id = request_pair(&mut host);
        let deadline = host.pairing.as_ref().unwrap().deadline;
        host.take_effects();
        host.expire_pairing(deadline);
        ui.commands.send(DevicesCommand::Allow(id)).unwrap();
        host.poll().unwrap();
        let effects = host.take_effects();
        assert!(effects
            .iter()
            .any(|effect| matches!(effect, Effect::Ui(DevicesEvent::PairExpired))));
        assert!(!sent(&effects)
            .iter()
            .any(|message| message["type"] == "pair-done"));
        assert!(host.trusted.devices().is_empty());

        // Opening or closing the PC's code is independent of its existing normal viewer.
        let second = scratch.0.join("other.json");
        let (mut host, ui) = controller(&second, true);
        establish(&mut host);
        ui.commands.send(DevicesCommand::StartPairing).unwrap();
        host.poll().unwrap();
        ui.commands.send(DevicesCommand::CancelPairing).unwrap();
        host.poll().unwrap();
        assert!(host.application_ready());
        assert!(host.pairing.is_none());
    }

    #[test]
    fn revoke_closes_an_established_viewer_and_invalidates_a_handshake_snapshot() {
        let scratch = Scratch::new();
        let (mut host, ui) = controller(&scratch.list(), true);
        establish(&mut host);
        host.take_effects();
        let id = string(&fixture()["handshake"]["viewer"]["id"]).to_owned();
        ui.commands
            .send(DevicesCommand::Revoke(id.clone()))
            .unwrap();
        host.poll().unwrap();
        assert!(!host.application_ready());
        assert!(trusted_devices::load(scratch.list())
            .unwrap()
            .get(&id)
            .is_none());
        assert_eq!(sent(&host.take_effects()), vec![admit_message([])]);

        let (mut host, ui) = controller(&scratch.0.join("pending.json"), true);
        host.peer_joined(&joined(false)).unwrap();
        host.receive(&fixture()["handshake"]["messages"]["authHello"].to_string())
            .unwrap();
        ui.commands.send(DevicesCommand::Revoke(id)).unwrap();
        host.poll().unwrap();
        host.receive(&fixture()["handshake"]["messages"]["authFinish"].to_string())
            .unwrap();
        assert!(!host.application_ready());
        assert!(host.viewer_epoch().is_none());
    }

    #[test]
    fn failed_revoke_keeps_the_trust_file_and_live_session() {
        let scratch = Scratch::new();
        let (mut host, ui) = controller(&scratch.list(), true);
        establish(&mut host);
        host.take_effects();
        // The first touch is throttled, so this backup path does not exist yet. A directory
        // there forces the atomic commit to fail without corrupting the original trust file.
        std::fs::create_dir(scratch.0.join("trusted.json.bak")).unwrap();
        ui.commands
            .send(DevicesCommand::Revoke(
                string(&fixture()["handshake"]["viewer"]["id"]).to_owned(),
            ))
            .unwrap();
        host.poll().unwrap();
        let effects = host.take_effects();
        assert!(host.application_ready());
        assert_eq!(
            trusted_devices::load(scratch.list())
                .unwrap()
                .devices()
                .len(),
            1
        );
        assert!(sent(&effects).is_empty());
        assert!(effects
            .iter()
            .any(|effect| matches!(effect, Effect::Ui(DevicesEvent::SaveError(_)))));
    }

    #[test]
    fn only_first_ctl_caps_updates_the_sanitized_device_name() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), true);
        establish(&mut host);
        let mut viewer = viewer_sealer();
        let name = format!(" \u{0000}{}\n", "é".repeat(80));
        host.receive(&ctl_json(
            &mut viewer,
            json!({"type":"caps", "caps":[], "name":name}),
        ))
        .unwrap();
        assert_eq!(host.trusted.devices()[0].name, "é".repeat(64));
        host.receive(&ctl_json(
            &mut viewer,
            json!({"type":"caps", "caps":[], "name":"Replacement"}),
        ))
        .unwrap();
        assert_eq!(host.trusted.devices()[0].name, "é".repeat(64));
        assert_eq!(
            trusted_devices::load(scratch.list()).unwrap().devices()[0].name,
            "é".repeat(64)
        );

        // A viewer whose first ctl is another endpoint need not send caps. Later caps are not
        // allowed to rename it, and raw plaintext caps can never mutate the trust file.
        establish(&mut host);
        let mut viewer = viewer_sealer();
        let first = ctl_json(&mut viewer, json!({"type":"stats"}));
        assert_eq!(host.receive(&first).unwrap().len(), 1);
        host.receive(&ctl_json(
            &mut viewer,
            json!({"type":"caps", "caps":[], "name":"Late"}),
        ))
        .unwrap();
        host.receive(r#"{"type":"caps","name":"Plaintext"}"#)
            .unwrap();
        assert_eq!(host.trusted.devices()[0].name, "é".repeat(64));
    }

    #[test]
    fn webrtc_gates_input_clipboard_and_files_until_both_binds_and_binds_once() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), true);
        establish(&mut host);
        host.take_effects();
        let f = fixture();
        let mut viewer = viewer_sealer();
        // Decision 23: lowercase hex (and an uppercase algorithm) in the SDPs is normalised before
        // signing and verifying, so the binds still match the fixture.
        let offer = format!(
            "v=0\r\na=fingerprint:{}\r\n",
            string(&f["handshake"]["dtls"]["viewer"]["localFingerprint"]).to_lowercase()
        );
        let inbound = host
            .receive(&ctl_json(&mut viewer, json!({"type":"offer","sdp":offer})))
            .unwrap();
        assert_eq!(inbound.len(), 1);
        assert!(!host.application_ready());
        for kind in ["clipboard", "file-offer", "media-control"] {
            assert!(host
                .receive(&ctl_json(&mut viewer, json!({"type":kind})))
                .unwrap()
                .is_empty());
            assert!(host
                .seal_text(&json!({"type":kind}).to_string())
                .unwrap()
                .is_none());
        }
        assert!(host
            .receive(&ctl(&mut viewer, "input", &[13, 0]))
            .unwrap()
            .is_empty());
        assert!(host.seal_cursor(&[128, 0]).unwrap().is_none());
        let answer = format!(
            "v=0\r\na=fingerprint:sha-1 {}\r\na=fingerprint:{}\r\n",
            ["0f"; 20].join(":"),
            string(&f["handshake"]["dtls"]["pc"]["localFingerprint"])
                .to_lowercase()
                .replace("sha-256", "SHA-256")
        );
        assert!(host.local_answer(&answer).unwrap());
        host.dtls_connected().unwrap();
        assert!(!host.application_ready());
        assert_eq!(
            sent(&host.take_effects()),
            vec![f["handshake"]["messages"]["authBindPc"].clone()]
        );
        host.dtls_connected().unwrap();
        assert!(sent(&host.take_effects()).is_empty());
        host.receive(&f["handshake"]["messages"]["authBind"].to_string())
            .unwrap();
        assert!(host.application_ready());
        assert!(host
            .take_effects()
            .iter()
            .any(|effect| matches!(effect, Effect::Bound)));
        assert!(matches!(
            host.receive(&ctl(&mut viewer, "input", &[13, 0]))
                .unwrap()
                .as_slice(),
            [Inbound::Input(_)]
        ));
    }

    #[test]
    fn webrtc_offer_without_sha256_fingerprint_ends_the_viewer() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), true);
        establish(&mut host);
        host.take_effects();
        let mut viewer = viewer_sealer();
        let offer = format!("v=0\r\na=fingerprint:sha-1 {}\r\n", ["0F"; 20].join(":"));
        let inbound = host
            .receive(&ctl_json(&mut viewer, json!({"type":"offer","sdp":offer})))
            .unwrap();
        assert!(inbound.is_empty());
        assert!(!host.application_ready());
        assert!(host.viewer_epoch().is_none());
        let effects = host.take_effects();
        // The ctl error goes out before the viewer is parked.
        let messages = sent(&effects);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["type"], "ctl");
        assert!(effects.iter().any(|effect| matches!(effect, Effect::Park)));
    }

    #[test]
    fn peer_replacement_fences_old_channels_and_preserves_opaque_epoch_bytes() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), true);
        establish(&mut host);
        assert_eq!(
            host.viewer_epoch(),
            Some(string(&fixture()["handshake"]["sessionEpoch"]))
        );
        host.take_effects();
        let opaque = "1a2b3c4d5e6f78901234567890abcdef0";
        host.peer_joined(
            &json!({"type":"peer-joined","mediaEpoch":opaque,"pairing":false}).to_string(),
        )
        .unwrap();
        assert_eq!(host.epoch.as_deref(), Some(opaque));
        assert!(host.viewer_epoch().is_none());
        assert!(!host.application_ready());
        assert!(matches!(host.take_effects().first(), Some(Effect::Park)));
        assert_eq!(host.park_cause(), "peer-joined");
        assert!(host
            .seal_text(r#"{"type":"clipboard","text":"secret"}"#)
            .unwrap()
            .is_none());
        assert!(host.seal_cursor(&[128]).unwrap().is_none());
        let mut viewer = viewer_sealer();
        assert!(host
            .receive(&ctl(&mut viewer, "input", &[13, 0]))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn host_caps_are_first_and_plaintext_drops_do_not_consume_ctl_sequence() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), true);
        establish(&mut host);
        let effects = host.take_effects();
        let messages = sent(&effects);
        assert_eq!(messages[0], fixture()["handshake"]["messages"]["authHost"]);
        assert_eq!(messages[1]["kind"], "caps");
        assert_eq!(messages[1]["seq"], 0);
        host.receive(r#"{"type":"clipboard","text":"untrusted"}"#)
            .unwrap();
        for _ in 0..100 {
            host.drop_plaintext();
        }
        assert!(host.application_ready());
        let envelope = host
            .seal_text(r#"{"type":"clipboard","text":"fresh"}"#)
            .unwrap()
            .unwrap();
        assert_eq!(envelope["seq"], 1);
        let mut opener = CtlOpener::new(&hex32(
            &fixture()["handshake"]["controlKeys"]["pcToViewerHex"],
        ));
        opener
            .open(
                "caps",
                0,
                &URL_SAFE_NO_PAD
                    .decode(string(&messages[1]["data"]))
                    .unwrap(),
            )
            .unwrap();
        let plaintext = opener
            .open(
                "clipboard",
                1,
                &URL_SAFE_NO_PAD.decode(string(&envelope["data"])).unwrap(),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&plaintext).unwrap(),
            json!({"type":"clipboard","text":"fresh"})
        );
    }

    #[test]
    fn last_seen_and_name_commits_republish_admission() {
        let scratch = Scratch::new();
        let (mut host, _) = controller_at(&scratch.list(), true, SystemTime::UNIX_EPOCH, false);
        establish(&mut host);
        let messages = sent(&host.take_effects());
        assert_eq!(messages.last(), Some(&fixture()["phase2"]["admit"]));
        assert_ne!(host.trusted.devices()[0].last_seen, "1970-01-01T00:00:00Z");
        let mut viewer = viewer_sealer();
        host.receive(&ctl_json(
            &mut viewer,
            json!({"type":"caps", "caps":[], "name":"Phone"}),
        ))
        .unwrap();
        assert_eq!(
            sent(&host.take_effects()),
            vec![fixture()["phase2"]["admit"].clone()]
        );
        assert_eq!(
            trusted_devices::load(scratch.list()).unwrap().devices()[0].name,
            "Phone"
        );
    }

    #[test]
    fn ctl_ping_and_pong_stay_encrypted_and_bye_parks_the_peer() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), true);
        establish(&mut host);
        let initial = sent(&host.take_effects());
        let caps = initial
            .iter()
            .find(|message| message["kind"] == "caps")
            .unwrap();
        let mut viewer = viewer_sealer();
        assert!(host
            .receive(&ctl_json(&mut viewer, json!({"type":"ping"})))
            .unwrap()
            .is_empty());
        let messages = sent(&host.take_effects());
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["type"], "ctl");
        assert_eq!(messages[0]["kind"], "pong");
        assert_eq!(messages[0]["seq"], 1);
        // Open seq zero as well: ping replies share the normal authenticated ctl counter.
        let mut opener = CtlOpener::new(&hex32(
            &fixture()["handshake"]["controlKeys"]["pcToViewerHex"],
        ));
        opener
            .open(
                "caps",
                0,
                &URL_SAFE_NO_PAD.decode(string(&caps["data"])).unwrap(),
            )
            .unwrap();
        let plaintext = opener
            .open(
                "pong",
                1,
                &URL_SAFE_NO_PAD
                    .decode(string(&messages[0]["data"]))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&plaintext).unwrap(),
            json!({"type":"pong"})
        );
        assert!(host
            .receive(&ctl_json(&mut viewer, json!({"type":"pong"})))
            .unwrap()
            .is_empty());
        assert!(host.take_effects().is_empty());
        assert!(host
            .receive(&ctl_json(&mut viewer, json!({"type":"bye"})))
            .unwrap()
            .is_empty());
        assert!(!host.application_ready());
        assert!(host
            .take_effects()
            .iter()
            .any(|effect| matches!(effect, Effect::Park)));
    }

    #[test]
    fn denied_or_relay_stopped_pairing_never_adds_trust() {
        let scratch = Scratch::new();
        let (mut host, ui) = controller(&scratch.list(), false);
        let id = request_pair(&mut host);
        host.take_effects();
        ui.commands.send(DevicesCommand::Deny(id)).unwrap();
        host.poll().unwrap();
        let effects = host.take_effects();
        assert_eq!(
            sent(&effects),
            vec![json!({"type":"pair-denied"}), pair_close_message()]
        );
        assert!(effects
            .iter()
            .any(|effect| matches!(effect, Effect::Ui(DevicesEvent::PairDenied))));
        assert!(host.trusted.devices().is_empty());
        request_pair(&mut host);
        host.take_effects();
        host.pair_closed();
        let effects = host.take_effects();
        assert!(effects
            .iter()
            .any(|effect| matches!(effect, Effect::Ui(DevicesEvent::PairStopped))));
        assert!(!effects
            .iter()
            .any(|effect| matches!(effect, Effect::Ui(DevicesEvent::PairFailed))));
        assert!(host.pairing.is_none());
        assert!(host.waiting_decision.is_none());
        assert!(host.trusted.devices().is_empty());
    }

    #[test]
    fn revoke_during_pairing_consumes_the_claimed_window() {
        let scratch = Scratch::new();
        // A different device is already paired. Revoking it during this new pairing must
        // neither retain a claimed window nor leave an actionable stale comparison number.
        let (mut host, ui) = controller(&scratch.list(), false);
        let other = bp_device_key::DeviceIdentity::from_seed(&[7; 32]);
        let other_id = other.id().to_string();
        host.trusted
            .add(
                &other_id,
                &URL_SAFE_NO_PAD.encode(other.public_key()),
                "Other",
                SystemTime::now(),
            )
            .unwrap();
        let id = request_pair(&mut host);
        host.take_effects();
        ui.commands.send(DevicesCommand::Revoke(other_id)).unwrap();
        host.poll().unwrap();
        assert!(host.pairing.is_none());
        assert!(!host.peer_pairing);
        assert!(host.waiting_decision.is_none());
        ui.commands.send(DevicesCommand::Allow(id)).unwrap();
        host.poll().unwrap();
        let effects = host.take_effects();
        assert!(!sent(&effects)
            .iter()
            .any(|message| message["type"] == "pair-done"));
        assert!(host.trusted.devices().is_empty());
    }

    #[test]
    fn a_decision_counts_only_for_the_pending_request() {
        let scratch = Scratch::new();
        let (mut host, ui) = controller(&scratch.list(), false);
        let id = request_pair(&mut host);
        host.take_effects();
        // A click left over from another request (another device ID) is ignored, both ways.
        let other = "0000-0000-0000-0000".to_owned();
        assert_ne!(other, id);
        ui.commands
            .send(DevicesCommand::Allow(other.clone()))
            .unwrap();
        ui.commands.send(DevicesCommand::Deny(other)).unwrap();
        host.poll().unwrap();
        let effects = host.take_effects();
        assert!(sent(&effects).is_empty());
        assert_eq!(host.waiting_decision.as_deref(), Some(id.as_str()));
        assert!(host.trusted.devices().is_empty());
        // The decision for the request on screen still goes through.
        ui.commands.send(DevicesCommand::Allow(id.clone())).unwrap();
        host.poll().unwrap();
        let effects = host.take_effects();
        assert!(sent(&effects)
            .iter()
            .any(|message| message["type"] == "pair-done"));
        assert_eq!(host.trusted.devices().len(), 1);
        assert!(host.waiting_decision.is_none());
        // A second click for the same, now decided, request changes nothing.
        ui.commands.send(DevicesCommand::Deny(id)).unwrap();
        host.poll().unwrap();
        assert!(sent(&host.take_effects()).is_empty());
        assert_eq!(host.trusted.devices().len(), 1);
    }

    /// Captures this thread's tracing output while `body` runs.
    fn captured_logs(body: impl FnOnce()) -> String {
        #[derive(Clone, Default)]
        struct Buffer(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Buffer {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let buffer = Buffer::default();
        let writer = buffer.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let _serial = crate::test_tracing::serial();
        tracing::subscriber::with_default(subscriber, body);
        let bytes = buffer.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    /// Every string in the pairing fixture that is secret material: the code in both forms, the
    /// relay admit value, and every value of the pairing messages except the viewer's device ID.
    fn pairing_secrets() -> Vec<String> {
        fn strings(value: &Value, out: &mut Vec<String>) {
            match value {
                Value::String(text) => out.push(text.clone()),
                Value::Array(items) => items.iter().for_each(|item| strings(item, out)),
                Value::Object(map) => map
                    .iter()
                    .filter(|(key, _)| key.as_str() != "type" && key.as_str() != "id")
                    .for_each(|(_, item)| strings(item, out)),
                _ => {}
            }
        }
        let f = fixture();
        let pair = &f["phase2"]["pairing"];
        let code = PairingCode::parse(string(&pair["code"])).unwrap();
        let pc = bp_device_key::DeviceId::parse(string(&pair["pcId"])).unwrap();
        let mut out = Vec::new();
        strings(&pair["messages"], &mut out);
        strings(&pair["wrongCodeViewerMac"], &mut out);
        strings(&f["handshake"]["messages"]["authFinish"], &mut out);
        // Keys, MACs, nonces and signatures; short labels such as roles and caps are not secrets.
        out.retain(|value| value.len() >= 32);
        out.extend([
            code.as_str().to_owned(),
            code.display().to_string(),
            URL_SAFE_NO_PAD.encode(code.admit_hash(&pc)),
        ]);
        out.sort();
        out.dedup();
        assert!(out.len() >= 4, "fixture secrets found: {}", out.len());
        out
    }

    fn assert_no_secrets(logs: &str) {
        for secret in pairing_secrets() {
            assert!(!logs.contains(&secret), "log leaked {secret:?}: {logs}");
        }
    }

    #[test]
    fn pairing_log_records_each_step_of_a_successful_pairing_without_secrets() {
        let scratch = Scratch::new();
        let (mut host, ui) = controller(&scratch.list(), false);
        let logs = captured_logs(|| {
            let id = request_pair(&mut host);
            ui.commands.send(DevicesCommand::Allow(id)).unwrap();
            host.poll().unwrap();
        });
        let viewer = host.trusted.devices()[0].id.clone();
        for step in [
            "pairing: window opened by the owner",
            "pairing: viewer arrived in the open pairing window",
            "pairing: viewer proof verified; waiting for the owner's decision",
            "pairing: owner allowed the viewer",
            "pairing: trusted device saved",
            "pairing: ended",
            "paired",
        ] {
            assert!(logs.contains(step), "missing {step:?} in {logs}");
        }
        assert!(logs.contains(&viewer), "viewer ID missing from {logs}");
        assert_no_secrets(&logs);
    }

    #[test]
    fn pairing_log_names_the_failed_check_and_the_viewer() {
        let scratch = Scratch::new();
        let (mut host, _) = controller(&scratch.list(), false);
        let f = fixture();
        let viewer = string(&f["phase2"]["pairing"]["messages"]["authHello"]["id"]).to_owned();
        let logs = captured_logs(|| {
            begin_pair(&mut host);
            let wrong =
                json!({"type":"pair-proof", "mac":f["phase2"]["pairing"]["wrongCodeViewerMac"]});
            host.receive(&wrong.to_string()).unwrap();
        });
        assert!(logs.contains("pairing: failed"), "{logs}");
        assert!(logs.contains("pair proof verification failed"), "{logs}");
        assert!(logs.contains("code mismatch"), "{logs}");
        assert!(logs.contains(&viewer), "viewer ID missing from {logs}");
        assert_no_secrets(&logs);
    }

    #[test]
    fn pairing_log_gives_the_reason_a_window_closed() {
        let scratch = Scratch::new();
        let (mut host, ui) = controller(&scratch.list(), false);
        let f = fixture();
        let code = || PairingCode::parse(string(&f["phase2"]["pairing"]["code"])).unwrap();
        let logs = captured_logs(|| {
            let now = Instant::now();
            host.start_pairing(code(), now, SystemTime::now());
            host.expire_pairing(now + PAIR_WINDOW);
            host.start_pairing(code(), now, SystemTime::now());
            ui.commands.send(DevicesCommand::CancelPairing).unwrap();
            host.poll().unwrap();
            host.start_pairing(code(), now, SystemTime::now());
            host.pair_closed();
            host.start_pairing(code(), now, SystemTime::now());
            host.terminate();
            // A pairing viewer with no open window is refused, and the log says so.
            host.peer_joined(&joined(true)).unwrap();
        });
        for reason in [
            "pairing expired",
            "pairing cancelled",
            "relay dropped the window",
            "relay closed pairing",
            "signaling connection ended",
            "viewer arrived without an unused pairing window",
        ] {
            assert!(logs.contains(reason), "missing {reason:?} in {logs}");
        }
        assert_no_secrets(&logs);
    }

    // ---------------------------------------------------------------- client log upload

    fn fixed_now() -> SystemTime {
        // 2026-11-02T14:00:00Z, the day of the contract fixture's lines.
        SystemTime::UNIX_EPOCH + Duration::from_millis(1_793_628_000_000)
    }

    fn logs_controller(list: &Path, logs: &Path) -> HostProtocol {
        let f = fixture();
        let viewer = &f["handshake"]["viewer"];
        let mut trusted = trusted_devices::load(list).unwrap();
        trusted
            .add(
                string(&viewer["id"]),
                string(&viewer["public"]),
                "Old name",
                SystemTime::now(),
            )
            .unwrap();
        let (host, _ui) = crate::devices_ui_api::channel();
        let upload = LogUpload::open_with(
            logs,
            log_upload::UploadLimits {
                clock: fixed_now,
                ..Default::default()
            },
        )
        .unwrap();
        HostProtocol::with_store_logs(
            bp_device_key::DeviceIdentity::from_seed(&hex32(&f["handshake"]["pc"]["seedHex"])),
            ORIGIN,
            Arc::new(Mutex::new(host)),
            trusted,
            Box::new(FixtureRandom),
            Some(upload),
        )
        .unwrap()
    }

    pub(super) fn pc_opener() -> CtlOpener {
        CtlOpener::new(&hex32(
            &fixture()["handshake"]["controlKeys"]["pcToViewerHex"],
        ))
    }

    /// The ctl messages among `effects`, opened in order with `opener`.
    pub(super) fn open_ctl(opener: &mut CtlOpener, effects: &[Effect]) -> Vec<Value> {
        sent(effects)
            .into_iter()
            .filter(|message| message["type"] == "ctl")
            .map(|message| {
                let plain = opener
                    .open(
                        string(&message["kind"]),
                        message["seq"].as_u64().unwrap(),
                        &URL_SAFE_NO_PAD.decode(string(&message["data"])).unwrap(),
                    )
                    .expect("ctl opens in sequence");
                serde_json::from_slice(&plain).unwrap()
            })
            .collect()
    }

    /// Polls until `want` ctl messages from the host arrived (the upload worker answers later).
    fn poll_ctl(host: &mut HostProtocol, opener: &mut CtlOpener, want: usize) -> Vec<Value> {
        let start = Instant::now();
        let mut out = Vec::new();
        while out.len() < want {
            host.poll().unwrap();
            out.extend(open_ctl(opener, &host.take_effects()));
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "waiting for {want} ctl messages, have {out:?}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        out
    }

    fn upload_message(name: &str) -> Value {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../fixtures/client-log-upload-contract.json"
        ))
        .unwrap();
        fixture["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|message| message["name"] == name)
            .unwrap()["json"]
            .clone()
    }

    pub(super) fn viewer_id() -> String {
        string(&fixture()["handshake"]["viewer"]["id"]).to_owned()
    }

    #[test]
    fn host_advertises_client_logs_v1_only_when_the_upload_is_available() {
        let scratch = Scratch::new();
        let mut host = logs_controller(&scratch.list(), &scratch.0.join("logs"));
        handshake(&mut host);
        let mut opener = pc_opener();
        let messages = open_ctl(&mut opener, &host.take_effects());
        assert_eq!(
            messages[0],
            json!({"type":"caps","caps":["control-aead-v1","dtls-bind-v1","client-logs-v1","monitor-previews-v1","window-list-v1","approval-v1"]})
        );
        // Without the upload the cap is absent, as before.
        let scratch2 = Scratch::new();
        let (mut plain, _) = controller(&scratch2.list(), true);
        handshake(&mut plain);
        let messages = open_ctl(&mut pc_opener(), &plain.take_effects());
        assert_eq!(
            messages[0],
            json!({"type":"caps","caps":["control-aead-v1","dtls-bind-v1","monitor-previews-v1","window-list-v1","approval-v1"]})
        );
    }

    #[test]
    fn logs_state_batch_ack_and_feedback_round_trip_over_the_sealed_channel() {
        let scratch = Scratch::new();
        let logs = scratch.0.join("logs");
        let mut host = logs_controller(&scratch.list(), &logs);
        // Only the handshake: no transport latch yet, uploads work for any authenticated viewer.
        handshake(&mut host);
        let mut pc = pc_opener();
        open_ctl(&mut pc, &host.take_effects());
        let mut viewer = viewer_sealer();

        // The viewer advertises the cap in its ctl caps; logs-state follows.
        host.receive(&ctl_json(
            &mut viewer,
            json!({"type":"caps","caps":["control-aead-v1","client-logs-v1"],"name":"Phone"}),
        ))
        .unwrap();
        host.take_effects();
        let state = poll_ctl(&mut host, &mut pc, 1);
        assert_eq!(state[0]["type"], "logs-state");
        assert_eq!(state[0]["cursors"], json!({}));
        assert_eq!(
            state[0]["limits"],
            upload_message("logs-state")["limits"],
            "limits are the contract's"
        );

        // The fixture batch is stored under the authenticated device id and acked.
        let batch = upload_message("logs-batch");
        assert!(host
            .receive(&ctl_json(&mut viewer, batch.clone()))
            .unwrap()
            .is_empty());
        let ack = poll_ctl(&mut host, &mut pc, 1);
        assert_eq!(ack[0], upload_message("logs-ack-ok"));
        let stored = std::fs::read_to_string(
            logs.join("clients")
                .join(viewer_id())
                .join("2026-11-02.jsonl"),
        )
        .unwrap();
        assert_eq!(stored.lines().count(), 2);
        assert!(stored.contains(&format!("\"device\":\"{}\"", viewer_id())));

        // Feedback: begin, chunk, and an ack only once the file is on disk.
        let mut begin = upload_message("feedback-begin");
        let png: Vec<u8> = [
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..],
            &[7; 12][..],
        ]
        .concat();
        begin["pngBytes"] = json!(png.len());
        host.receive(&ctl_json(&mut viewer, begin)).unwrap();
        let mut chunk = upload_message("feedback-chunk");
        chunk["data"] = json!(base64::engine::general_purpose::STANDARD.encode(&png));
        host.receive(&ctl_json(&mut viewer, chunk)).unwrap();
        let ack = poll_ctl(&mut host, &mut pc, 1);
        assert_eq!(ack[0], upload_message("feedback-ack-ok"));
        let saved: Vec<_> = std::fs::read_dir(logs.join("feedback"))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(saved.len(), 2, "{saved:?}");
        assert!(saved
            .iter()
            .all(|name| name.contains(&format!("-{}.", viewer_id()))));
        assert!(
            !host.application_ready(),
            "uploads did not latch a transport"
        );
    }

    #[test]
    fn viewer_capabilities_are_known_only_for_the_authenticated_viewer_that_sent_them() {
        let scratch = Scratch::new();
        let logs = scratch.0.join("logs");
        let mut host = logs_controller(&scratch.list(), &logs);
        let cap = crate::monitor_previews::CAPABILITY;
        assert!(!host.viewer_has_cap(cap), "no session yet");
        handshake(&mut host);
        let mut pc = pc_opener();
        open_ctl(&mut pc, &host.take_effects());
        let mut viewer = viewer_sealer();
        assert!(!host.viewer_has_cap(cap), "the viewer did not offer it");
        host.receive(&ctl_json(
            &mut viewer,
            json!({"type":"caps","caps":["monitor-previews-v1"]}),
        ))
        .unwrap();
        assert!(host.viewer_has_cap(cap));
        assert!(!host.viewer_has_cap("something-else"));
        host.peer_left();
        host.take_effects();
        assert!(!host.viewer_has_cap(cap), "gone with the session");
        handshake(&mut host);
        assert!(!host.viewer_has_cap(cap), "a new viewer starts without it");
    }

    #[test]
    fn cursor_resumes_after_a_reconnect_and_a_resent_batch_is_not_stored_twice() {
        let scratch = Scratch::new();
        let logs = scratch.0.join("logs");
        let mut host = logs_controller(&scratch.list(), &logs);
        for round in 0..2 {
            handshake(&mut host);
            let mut pc = pc_opener();
            open_ctl(&mut pc, &host.take_effects());
            let mut viewer = viewer_sealer();
            host.receive(&ctl_json(
                &mut viewer,
                json!({"type":"caps","caps":["client-logs-v1"]}),
            ))
            .unwrap();
            let state = poll_ctl(&mut host, &mut pc, 1);
            if round == 0 {
                assert_eq!(state[0]["cursors"], json!({}));
            } else {
                assert_eq!(
                    state[0]["cursors"],
                    json!({"app-android-core": "2026-11-02T13:45:13.001Z#000044"})
                );
            }
            host.receive(&ctl_json(&mut viewer, upload_message("logs-batch")))
                .unwrap();
            let ack = poll_ctl(&mut host, &mut pc, 1);
            assert_eq!(ack[0], upload_message("logs-ack-ok"));
            host.peer_left();
            host.take_effects();
        }
        let stored = std::fs::read_to_string(
            logs.join("clients")
                .join(viewer_id())
                .join("2026-11-02.jsonl"),
        )
        .unwrap();
        assert_eq!(
            stored.lines().count(),
            2,
            "the resent batch was not written again"
        );
    }

    #[test]
    fn upload_messages_without_the_capability_or_authentication_are_dropped() {
        let scratch = Scratch::new();
        let logs = scratch.0.join("logs");
        let mut host = logs_controller(&scratch.list(), &logs);

        // No authenticated session at all.
        let log = captured_logs(|| {
            host.upload_message("logs-batch", &upload_message("logs-batch").to_string());
        });
        assert!(
            log.contains("client log message before authentication"),
            "{log}"
        );
        assert!(host.take_effects().is_empty());

        // Authenticated, but the viewer never offered client-logs-v1.
        handshake(&mut host);
        let mut pc = pc_opener();
        open_ctl(&mut pc, &host.take_effects());
        let mut viewer = viewer_sealer();
        host.receive(&ctl_json(&mut viewer, json!({"type":"caps","caps":[]})))
            .unwrap();
        for name in ["logs-batch", "feedback-begin"] {
            assert!(host
                .receive(&ctl_json(&mut viewer, upload_message(name)))
                .unwrap()
                .is_empty());
        }
        std::thread::sleep(Duration::from_millis(100));
        host.poll().unwrap();
        assert!(host.take_effects().is_empty(), "nothing is answered");
        assert!(!logs.join("clients").join(viewer_id()).exists());
        assert!(std::fs::read_dir(logs.join("feedback"))
            .unwrap()
            .next()
            .is_none());
        assert_eq!(host.upload.as_ref().unwrap().ignored(), 2);

        // A pairing viewer has no ctl and no upload.
        let scratch2 = Scratch::new();
        let (mut pairing_host, _ui) = controller(&scratch2.list(), false);
        begin_pair(&mut pairing_host);
        let log = captured_logs(|| {
            pairing_host.upload_message("logs-batch", &upload_message("logs-batch").to_string());
        });
        assert!(
            log.contains("client log message before authentication"),
            "{log}"
        );
    }

    #[test]
    fn a_new_viewer_does_not_receive_answers_meant_for_the_previous_one() {
        let scratch = Scratch::new();
        let mut host = logs_controller(&scratch.list(), &scratch.0.join("logs"));
        handshake(&mut host);
        let mut pc = pc_opener();
        open_ctl(&mut pc, &host.take_effects());
        let mut viewer = viewer_sealer();
        host.receive(&ctl_json(
            &mut viewer,
            json!({"type":"caps","caps":["client-logs-v1"]}),
        ))
        .unwrap();
        // The viewer leaves before the worker's logs-state is polled.
        host.peer_left();
        host.take_effects();
        std::thread::sleep(Duration::from_millis(100));
        host.poll().unwrap();
        assert!(host.take_effects().is_empty());
    }
}
