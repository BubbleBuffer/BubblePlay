//! The secure desktop on screen: what the host's `desktop-state` says about it, and the Deny
//! request. Mirrors `handleDesktopState`, `secureDeny.onclick` and the `secure-action-result` case
//! in `worker/public/receiver.js`.

use std::time::{Duration, Instant};

use super::{utf16_prefix, SessionControls, MAX_ERROR_CHARS};
use crate::model::secure::SecureKind;
use crate::model::SecureDesktop;

/// How long Deny waits for the host's answer before it says so (the web's 8 s timer).
const DENY_ANSWER: Duration = Duration::from_secs(8);
/// What the person reads when the host never answered.
const NO_ANSWER: &str = "no answer from the PC";

#[derive(Debug, Default)]
pub(super) struct SecureState {
    /// The last `desktop` the host named was `secure`; a message without one keeps it.
    on: bool,
    kind: SecureKind,
    view: bool,
    deny: bool,
    input: bool,
    /// When Deny was pressed, until the host answers.
    pending: Option<Instant>,
    error: Option<String>,
    /// Deny is waiting to be written on the socket.
    queued: bool,
    /// No picture has been shown yet: the web viewer shows its starting-stream card instead of
    /// this one until the first frame is presented.
    starting: bool,
}

impl SecureState {
    /// What the session screen shows; `None` when no secure desktop is on screen.
    pub(super) fn view(&self) -> Option<SecureDesktop> {
        if !self.on || self.starting {
            return None;
        }
        let waiting = self.pending.filter(|at| at.elapsed() < DENY_ANSWER).is_some();
        let silent = self.pending.is_some() && !waiting;
        Some(SecureDesktop {
            kind: self.kind,
            view: self.view,
            deny: self.deny,
            input: self.input,
            deny_pending: waiting,
            deny_error: if silent {
                Some(NO_ANSWER.to_owned())
            } else {
                self.error.clone()
            },
        })
    }

    fn forget_deny(&mut self) {
        self.pending = None;
        self.error = None;
        self.queued = false;
    }

    /// A `desktop-state`. Returns whether what the screen shows changed.
    fn apply(&mut self, desktop: Option<&str>, kind: Option<&str>, capabilities: Option<&[String]>) -> bool {
        let before = self.view();
        if let Some(desktop @ ("default" | "secure" | "none")) = desktop {
            self.on = desktop == "secure";
        }
        if self.on {
            let next = SecureKind::from_wire(kind);
            if next != self.kind {
                self.forget_deny();
            }
            self.kind = next;
            let has = |name: &str| capabilities.is_some_and(|all| all.iter().any(|c| c == name));
            (self.view, self.deny, self.input) = (has("view"), has("deny"), has("input"));
        } else {
            *self = Self { starting: self.starting, ..Self::default() };
        }
        before != self.view()
    }
}

impl SessionControls {
    /// The stream has no picture yet (`true`) or has shown one (`false`). The secure card waits
    /// for the picture.
    pub(crate) fn stream_starting(&self, starting: bool) {
        self.update(|state| {
            let changed = state.secure.starting != starting;
            state.secure.starting = starting;
            ((), changed && state.secure.on)
        });
    }

    /// The host's `desktop-state`: which desktop is on screen, and for a secure one its kind and
    /// what this viewer may do there. A `desktop` other than `default`, `secure` or `none` keeps
    /// the last one.
    pub(crate) fn secure_desktop_state(
        &self,
        desktop: Option<&str>,
        kind: Option<&str>,
        capabilities: Option<&[String]>,
    ) {
        self.update(|state| ((), state.secure.apply(desktop, kind, capabilities)));
    }

    /// The Deny button: queue the request. Ignored while one waits for its answer and unless the
    /// host offers it. Returns whether it was queued.
    pub fn deny_secure_prompt(&self) -> bool {
        self.update(|state| {
            let secure = &mut state.secure;
            let waiting = secure.pending.is_some_and(|at| at.elapsed() < DENY_ANSWER);
            if !secure.on || !secure.deny || waiting {
                return (false, false);
            }
            secure.pending = Some(Instant::now());
            secure.error = None;
            secure.queued = true;
            (true, true)
        })
    }

    /// Whether a Deny is waiting to be written; clears it.
    pub(crate) fn take_secure_deny(&self) -> bool {
        self.update(|state| (std::mem::take(&mut state.secure.queued), false))
    }

    /// The host's `secure-action-result` for `deny`.
    pub(crate) fn secure_deny_answer(&self, ok: bool, reason: Option<&str>) {
        self.update(|state| {
            let secure = &mut state.secure;
            secure.pending = None;
            secure.error = (!ok).then(|| match reason.filter(|text| !text.is_empty()) {
                Some(text) => utf16_prefix(text, MAX_ERROR_CHARS),
                None => "failed".to_owned(),
            });
            ((), secure.on)
        });
    }

    /// The socket ended: a Deny not yet written, or one awaiting its answer, is dropped.
    pub(crate) fn secure_epoch_restart(&self) {
        self.update(|state| {
            let changed = state.secure.pending.is_some();
            state.secure.pending = None;
            state.secure.queued = false;
            ((), changed)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secure_of(controls: &SessionControls) -> SecureDesktop {
        match controls.snapshot().secure {
            Some(secure) => secure,
            None => panic!("no secure desktop on screen"),
        }
    }

    fn caps(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn deny_needs_the_host_offer_and_waits_for_its_answer() {
        let controls = SessionControls::new();
        // No secure desktop, no Deny.
        assert!(!controls.deny_secure_prompt());
        controls.secure_desktop_state(Some("secure"), Some("uac"), Some(caps(&["view"]).as_slice()));
        assert!(!controls.deny_secure_prompt());

        controls.secure_desktop_state(Some("secure"), Some("uac"), Some(caps(&["view", "deny"]).as_slice()));
        let shown = secure_of(&controls);
        assert_eq!((shown.kind, shown.view, shown.deny, shown.input), (SecureKind::Uac, true, true, false));
        assert!(controls.deny_secure_prompt());
        // A second press waits for the answer; the request is written once.
        assert!(!controls.deny_secure_prompt());
        assert!(controls.take_secure_deny());
        assert!(!controls.take_secure_deny());
        assert!(secure_of(&controls).deny_pending);

        controls.secure_deny_answer(false, Some("helper busy"));
        let shown = secure_of(&controls);
        assert!(!shown.deny_pending);
        assert_eq!(shown.deny_error.as_deref(), Some("helper busy"));
        // A new kind of prompt forgets the failure; leaving the secure desktop forgets everything.
        controls.secure_desktop_state(Some("secure"), Some("lock"), Some(caps(&["view", "input"]).as_slice()));
        assert_eq!(secure_of(&controls).deny_error, None);
        controls.secure_desktop_state(Some("default"), None, None);
        assert_eq!(controls.snapshot().secure, None);
    }

    #[test]
    fn a_message_without_a_desktop_keeps_the_secure_screen_and_rereads_its_details() {
        let controls = SessionControls::new();
        controls.secure_desktop_state(Some("secure"), Some("uac"), Some(caps(&["view", "deny", "x"]).as_slice()));
        // As on the web: no `secureKind` is `Other`, and no capabilities are none.
        controls.secure_desktop_state(None, None, None);
        let shown = secure_of(&controls);
        assert_eq!((shown.kind, shown.view, shown.deny), (SecureKind::Other, false, false));
        // An unknown desktop leaves it.
        controls.secure_desktop_state(Some("elsewhere"), None, None);
        assert!(controls.snapshot().secure.is_some());
    }

    #[test]
    fn the_secure_card_waits_for_the_first_picture_as_on_the_web() {
        let controls = SessionControls::new();
        controls.stream_starting(true);
        controls.secure_desktop_state(Some("secure"), Some("uac"), Some(caps(&["view"]).as_slice()));
        assert_eq!(controls.snapshot().secure, None);
        assert_eq!(controls.snapshot().notice, None);
        controls.stream_starting(false);
        assert_eq!(secure_of(&controls).kind, SecureKind::Uac);
        // A reset of the gate mid-stream hides it again until the next picture.
        controls.stream_starting(true);
        assert_eq!(controls.snapshot().secure, None);
    }
}
