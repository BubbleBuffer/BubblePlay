//! Ask-first access, the viewer's half (`docs/architecture/device-access.md`).
//!
//! A PC that asks its owner offers `approval-v1`. The viewer then holds its offer, media start,
//! input and everything else until the PC's ctl `approval` message says `allowed`. This file holds
//! the wire parts: the message, the token a reconnect of the same session sends back, and the
//! texts the connect error carries when the owner said no or did not answer. The waiting itself
//! is in `session/approval.rs`.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

/// The capability both sides list in their `caps`. The viewer offers it in its first ctl `caps`
/// only; the `auth-hello` caps stay as the contract fixtures have them.
pub const CAP_APPROVAL: &str = "approval-v1";

/// The connect error text when the owner chose Deny. The app reads it back
/// ([`super::approval_outcome`]), so it is one place.
pub const DENIED: &str = "The PC did not allow this connection";
/// The connect error text when nobody answered within the PC's wait.
pub const TIMED_OUT: &str = "The PC did not answer in time";

/// Time added to the wait the PC announced before the viewer gives up on a silent PC.
pub(crate) const GRACE: Duration = Duration::from_secs(10);
/// The PC's wait when its `waiting` message carries no (or a silly) `seconds`.
const FALLBACK_SECONDS: u64 = 30;
const MAX_SECONDS: u64 = 120;

/// One `approval` message from the PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Approval {
    /// In. After an owner's Allow it carries the token for reconnects of this session.
    Allowed { resume: Option<String> },
    /// The owner is being asked; the PC waits up to `seconds`.
    Waiting { seconds: u64 },
    Denied,
    TimedOut,
}

/// Reads a ctl `approval` body; anything else (or a state this viewer does not know) is `None`.
pub(crate) fn parse(text: &str) -> Option<Approval> {
    let value: Value = serde_json::from_str(text).ok()?;
    if value["type"] != "approval" {
        return None;
    }
    match value["state"].as_str()? {
        "allowed" => Some(Approval::Allowed {
            resume: value["resume"]
                .as_str()
                .filter(|token| valid_token(token))
                .map(str::to_owned),
        }),
        "waiting" => Some(Approval::Waiting {
            seconds: value["seconds"]
                .as_u64()
                .map_or(FALLBACK_SECONDS, |seconds| seconds.clamp(1, MAX_SECONDS)),
        }),
        "denied" => Some(Approval::Denied),
        "timeout" => Some(Approval::TimedOut),
        _ => None,
    }
}

/// The web viewer's rule for a token: 1 to 128 printable ASCII characters.
fn valid_token(token: &str) -> bool {
    (1..=128).contains(&token.len()) && token.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

/// What the session keeps for ask-first access. Memory only; it ends with the run.
#[derive(Debug, Default)]
pub(crate) struct Ask {
    resume: Mutex<Option<String>>,
    host_asks: AtomicBool,
}

impl Ask {
    pub(crate) fn set_resume(&self, token: Option<String>) {
        *self.resume.lock().unwrap_or_else(|e| e.into_inner()) = token;
    }

    /// Whether the PC of this connection offered `approval-v1`.
    pub(crate) fn set_host_asks(&self, on: bool) {
        self.host_asks.store(on, Relaxed);
    }

    pub(crate) fn host_asks(&self) -> bool {
        self.host_asks.load(Relaxed)
    }

    /// The viewer's first ctl `caps` body, with the resume token of this session when one is
    /// held (an automatic reconnect), so the PC does not ask its owner again.
    pub(crate) fn caps_message(&self, caps: String) -> String {
        let token = self.resume.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(token) = token else {
            return caps;
        };
        match serde_json::from_str::<Value>(&caps) {
            Ok(Value::Object(mut message)) => {
                message.insert("resume".to_owned(), Value::String(token));
                Value::Object(message).to_string()
            }
            _ => caps,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The five answers of the contract, and what a viewer must not take from a malformed one.
    #[test]
    fn the_pcs_answers_are_read_as_the_contract_has_them() {
        let read = |value: Value| parse(&value.to_string());
        assert_eq!(
            read(json!({"type": "approval", "state": "allowed", "resume": "tok-1"})),
            Some(Approval::Allowed { resume: Some("tok-1".into()) })
        );
        assert_eq!(
            read(json!({"type": "approval", "state": "allowed"})),
            Some(Approval::Allowed { resume: None })
        );
        assert_eq!(
            read(json!({"type": "approval", "state": "waiting", "seconds": 30})),
            Some(Approval::Waiting { seconds: 30 })
        );
        assert_eq!(
            read(json!({"type": "approval", "state": "denied", "retryInSecs": 15})),
            Some(Approval::Denied)
        );
        assert_eq!(
            read(json!({"type": "approval", "state": "timeout", "retryInSecs": 15})),
            Some(Approval::TimedOut)
        );
        // A token with a space, or one that is too long, is not kept; the session still goes on.
        assert_eq!(
            read(json!({"type": "approval", "state": "allowed", "resume": "a b"})),
            Some(Approval::Allowed { resume: None })
        );
        assert_eq!(read(json!({"type": "approval", "state": "maybe"})), None);
        assert_eq!(read(json!({"type": "caps", "state": "allowed"})), None);
    }

    /// A reconnect of the same session sends the token; a first connect sends none.
    #[test]
    fn the_resume_token_rides_in_the_caps_only_once_one_is_held() {
        let ask = Ask::default();
        let caps = json!({"type": "caps", "caps": ["approval-v1"], "name": "PC"}).to_string();
        assert_eq!(ask.caps_message(caps.clone()), caps);
        ask.set_resume(Some("tok-2".to_owned()));
        let sent: Value = serde_json::from_str(&ask.caps_message(caps.clone())).unwrap();
        assert_eq!(sent["resume"], "tok-2");
        assert_eq!(sent["caps"], json!(["approval-v1"]));
        ask.set_resume(None);
        assert_eq!(ask.caps_message(caps.clone()), caps);
    }
}
