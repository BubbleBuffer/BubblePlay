//! Error types for the net module.

use std::fmt;

use crate::model::{Answerer, ConnError, Outcome};

/// Errors from the net module. Transient errors never leave [`crate::net::run`];
/// they reconnect. Only the fatal ones are returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    /// The relay URL is malformed or not an origin (fatal).
    InvalidRelayUrl(String),
    /// `http://` or `ws://` to a host that is not loopback (fatal).
    PlaintextRefused(String),
    /// A WebSocket upgrade answered 401 or 403 (fatal).
    Auth(u16),
    /// The relay closed `/ws` with 1008, before or after `hello-ok`: the signed hello or
    /// proof was refused, or this viewer is not (or no longer) admitted to the PC (fatal).
    NotAdmitted,
    /// The relay sent `{"type":"error"}` on `/ws` (fatal).
    RelayError(String),
    /// Handshake failed or timed out (transient).
    Handshake(String),
    /// A relay message broke the contract (transient).
    Protocol(String),
    /// Socket I/O or WebSocket framing failed (transient).
    Socket(String),
    /// A socket heard nothing for the dead interval (transient).
    Stalled(&'static str),
    /// No decoded frame after the first-frame retry (transient).
    FirstFrameTimeout,
    /// The device-key handshake, pairing or `ctl` channel failed, or the PC refused the
    /// session (fatal): a wrong or unpaired PC, a broken `ctl`
    /// sequence, a missing mandatory capability.
    DeviceKeys(String),
}

impl NetError {
    /// True when retrying cannot help, so `run` returns this error.
    pub fn is_fatal(&self) -> bool {
        matches!(
            self,
            NetError::InvalidRelayUrl(_)
                | NetError::PlaintextRefused(_)
                | NetError::Auth(_)
                | NetError::NotAdmitted
                | NetError::RelayError(_)
                | NetError::DeviceKeys(_)
        )
    }
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NetError::InvalidRelayUrl(url) => write!(f, "invalid relay URL: {url}"),
            NetError::PlaintextRefused(url) => {
                write!(
                    f,
                    "plaintext relay refused (only https, or http to a loopback host): {url}"
                )
            }
            NetError::Auth(status) => write!(f, "relay refused the session (HTTP {status})"),
            NetError::NotAdmitted => write!(
                f,
                "the relay refused this viewer key (not admitted to the PC, or a bad proof)"
            ),
            NetError::RelayError(message) => write!(f, "relay error: {message}"),
            NetError::Handshake(message) => write!(f, "handshake failed: {message}"),
            NetError::Protocol(message) => write!(f, "protocol error: {message}"),
            NetError::Socket(message) => write!(f, "socket error: {message}"),
            NetError::Stalled(name) => write!(f, "{name} socket silent past the dead interval"),
            NetError::FirstFrameTimeout => write!(f, "no first frame after retry"),
            NetError::DeviceKeys(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for NetError {}

/// The text of the error `start_stream` gives when the device key is not unlocked.
pub const KEY_LOCKED: &str = "the viewer key is not unlocked";

/// The text of the decoder error (`media::NoHardwareVideoDecoder`).
const NO_DECODER: &str = "no hardware video decoder";

/// What a failed connect means to the person. The session reports its end as text; this is the
/// one place that reads it, from the texts this crate itself produces (the player puts "network: " or "stream: " in front) (pinned by the test
/// below), so a reworded screen text never changes the outcome.
pub fn classify_connect_error(text: &str) -> ConnError {
    let lower = text.to_lowercase();
    if lower.contains("pc key changed") {
        ConnError::PcKeyChanged
    } else if lower.contains(NO_DECODER) {
        ConnError::NoHardwareDecoder {
            codec: "H.264".to_owned(),
            detail: text.to_owned(),
        }
    } else if lower.contains("first frame") {
        ConnError::NoFirstFrame { secs: 10 }
    } else if lower.contains(&super::phase2::NO_DEVICE_KEYS.to_lowercase()) {
        ConnError::PcOffline
    } else if lower.contains(KEY_LOCKED) {
        ConnError::KeyLocked
    } else if lower.contains("socket error")
        || lower.contains("handshake failed")
        || lower.ends_with("socket silent past the dead interval")
    {
        ConnError::RelayUnreachable
    } else {
        ConnError::Other {
            message: text.to_owned(),
        }
    }
}

/// Whether a failed connect is the PC's ask-first answer: its owner chose Deny, or nobody
/// answered. Those end as their own outcome, not as a connect error.
pub fn approval_outcome(text: &str) -> Option<Outcome> {
    let lower = text.to_lowercase();
    if lower.contains(&super::approval::DENIED.to_lowercase()) {
        Some(Outcome::Denied { by: Answerer::Pc })
    } else if lower.contains(&super::approval::TIMED_OUT.to_lowercase()) {
        Some(Outcome::TimedOut)
    } else {
        None
    }
}

impl From<super::phase2::Phase2Error> for NetError {
    fn from(error: super::phase2::Phase2Error) -> Self {
        NetError::DeviceKeys(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each way a connect ends, built from the real error types, lands in its own state; an
    /// unknown reason keeps its text.
    #[test]
    fn connect_errors_land_in_their_own_state() {
        let decoder = crate::media::NoHardwareVideoDecoder {
            codec: crate::media::Codec::H264,
            reason: "no adapter",
        };
        let cases: Vec<(String, ConnError)> = vec![
            ("network: This PC is not reachable".to_owned(), ConnError::PcOffline),
            ("stream: handshake failed: HTTP 503".to_owned(), ConnError::RelayUnreachable),
            (NetError::DeviceKeys(super::super::phase2::NO_DEVICE_KEYS.into()).to_string(), ConnError::PcOffline),
            (NetError::Socket("reset".into()).to_string(), ConnError::RelayUnreachable),
            (NetError::Handshake("timed out".into()).to_string(), ConnError::RelayUnreachable),
            (NetError::Stalled("signaling").to_string(), ConnError::RelayUnreachable),
            (NetError::FirstFrameTimeout.to_string(), ConnError::NoFirstFrame { secs: 10 }),
            (NetError::DeviceKeys("PC key changed (expected abc)".into()).to_string(), ConnError::PcKeyChanged),
            (KEY_LOCKED.to_owned(), ConnError::KeyLocked),
            (decoder.to_string(), ConnError::NoHardwareDecoder { codec: "H.264".into(), detail: decoder.to_string() }),
            (NetError::Auth(403).to_string(), ConnError::Other { message: NetError::Auth(403).to_string() }),
        ];
        for (text, want) in cases {
            assert_eq!(classify_connect_error(&text), want, "{text}");
        }
    }

    /// The owner's Deny and a silent PC come out of the session as the errors the app reads back
    /// as `Denied` and `TimedOut`; a plain failure is neither.
    #[test]
    fn the_pcs_ask_first_answers_land_in_their_own_outcome() {
        let denied = NetError::DeviceKeys(super::super::approval::DENIED.into());
        let silent = NetError::DeviceKeys(super::super::approval::TIMED_OUT.into());
        assert!(denied.is_fatal() && silent.is_fatal(), "no reconnect after an answer");
        assert_eq!(
            approval_outcome(&format!("network: {denied}")),
            Some(Outcome::Denied { by: Answerer::Pc })
        );
        assert_eq!(approval_outcome(&silent.to_string()), Some(Outcome::TimedOut));
        assert_eq!(approval_outcome(&NetError::Socket("reset".into()).to_string()), None);
        assert!(matches!(classify_connect_error(&denied.to_string()), ConnError::Other { .. }));
    }
}
