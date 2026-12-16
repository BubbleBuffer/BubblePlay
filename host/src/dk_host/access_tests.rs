//! The admission gate: what an "ask first" device can and cannot do before the owner allows it.

use std::time::{Duration, Instant};

use bp_device_key::phase2::{CtlOpener, CtlSealer};
use serde_json::{json, Value};

use super::access::{ASK_WINDOW, COOLDOWN, RESUME_WINDOW};
use super::tests::{
    controller, ctl, ctl_json, fixture, joined, open_ctl, pc_opener, string, viewer_id,
    viewer_sealer, wss_start, Scratch,
};
use super::{Effect, HostProtocol, Inbound};
use crate::devices_ui_api::{Access, DevicesCommand, DevicesEvent, UiEnds};

mod reconnect;

/// One host, one device that the test may switch to "ask", and the current connection's keys.
struct Pc {
    host: HostProtocol,
    ui: UiEnds,
    opener: CtlOpener,
    viewer: CtlSealer,
    _scratch: Scratch,
}

/// What came out of the host since the last `drain`.
#[derive(Default)]
struct Out {
    /// Opened ctl messages, in order (the PC's `caps` first).
    ctl: Vec<Value>,
    ui: Vec<DevicesEvent>,
    parked: bool,
}

impl Out {
    fn approval(&self, state: &str) -> Option<&Value> {
        self.ctl
            .iter()
            .find(|message| message["type"] == "approval" && message["state"] == state)
    }
    fn asked(&self) -> bool {
        self.ui
            .iter()
            .any(|event| matches!(event, DevicesEvent::AccessRequest { .. }))
    }
    fn popup_closed(&self) -> bool {
        self.ui
            .iter()
            .any(|event| matches!(event, DevicesEvent::AccessEnded { .. }))
    }
}

impl Pc {
    fn new(access: Access) -> Self {
        let scratch = Scratch::new();
        let (mut host, ui) = controller(&scratch.list(), true);
        host.trusted.set_access(&viewer_id(), access).unwrap();
        Self {
            host,
            ui,
            opener: pc_opener(),
            viewer: viewer_sealer(),
            _scratch: scratch,
        }
    }

    /// A fresh connection that proved its identity (nothing sent yet, no transport).
    fn connect(&mut self) -> Out {
        self.opener = pc_opener();
        self.viewer = viewer_sealer();
        let f = fixture();
        self.host.peer_joined(&joined(false)).unwrap();
        for name in ["authHello", "authFinish"] {
            self.host
                .receive(&f["handshake"]["messages"][name].to_string())
                .unwrap();
        }
        self.drain()
    }

    fn drain(&mut self) -> Out {
        let effects = self.host.take_effects();
        let mut out = Out {
            ctl: open_ctl(&mut self.opener, &effects),
            ..Out::default()
        };
        for effect in effects {
            match effect {
                Effect::Ui(event) => out.ui.push(event),
                Effect::Park => out.parked = true,
                _ => {}
            }
        }
        out
    }

    fn say(&mut self, message: Value) -> Vec<Inbound> {
        self.host
            .receive(&ctl_json(&mut self.viewer, message))
            .unwrap()
    }

    /// The viewer's first ctl: `caps`, with `approval-v1` unless `aware` is false.
    fn caps(&mut self, aware: bool, resume: Option<&str>) -> Out {
        let caps = if aware {
            json!(["approval-v1"])
        } else {
            json!([])
        };
        let mut message = json!({"type": "caps", "caps": caps});
        if let Some(token) = resume {
            message["resume"] = json!(token);
        }
        self.say(message);
        self.drain()
    }

    fn command(&mut self, command: DevicesCommand) {
        self.ui.commands.send(command).unwrap();
        self.host.poll().unwrap();
    }

    /// Everything a connected viewer could use, tried on the current connection. Returns what
    /// reached the application.
    fn try_everything(&mut self) -> usize {
        let epoch = fixture()["handshake"]["sessionEpoch"].clone();
        let mut reached = self
            .host
            .receive(&ctl(&mut self.viewer, "input", &[13, 0]))
            .unwrap()
            .len();
        for message in [
            wss_start(&epoch, 4),
            json!({"type": "clipboard"}),
            json!({"type": "file-offer"}),
            json!({"type": "ice"}),
            json!({"type": "window-list"}),
        ] {
            reached += self.say(message).len();
        }
        reached
    }

    fn nothing_started(&self) -> bool {
        self.host.viewer_epoch().is_none()
            && !self.host.application_ready()
            && !self.host.viewer_has_cap("monitor-previews-v1")
    }
}

#[test]
fn an_ask_device_starts_nothing_before_allow_on_either_transport() {
    // WebRTC and WSS are tried on separate connections of the same PC.
    let mut pc = Pc::new(Access::Ask);
    let _ = pc.connect();
    let out = pc.caps(true, None);
    assert!(out.asked(), "the popup is requested");
    assert!(out.approval("waiting").is_some());
    // Offer, media start, input, clipboard, files, ice: nothing gets through, nothing latches.
    let offer = format!(
        "v=0\r\na=fingerprint:{}\r\n",
        string(&fixture()["handshake"]["dtls"]["viewer"]["localFingerprint"])
    );
    assert_eq!(pc.say(json!({"type": "offer", "sdp": offer})).len(), 0);
    assert_eq!(pc.try_everything(), 0);
    assert!(pc.nothing_started());
    assert_eq!(pc.host.session.mode(), Some(crate::dk_session::Mode::Unset));

    // The owner allows: the same connection now works over WSS.
    let id = viewer_id();
    pc.command(DevicesCommand::AccessAllow(id));
    let out = pc.drain();
    assert!(out
        .approval("allowed")
        .is_some_and(|m| m["resume"].is_string()));
    assert!(out.popup_closed());
    let epoch = fixture()["handshake"]["sessionEpoch"].clone();
    assert_eq!(pc.say(wss_start(&epoch, 4)).len(), 1);
    assert!(pc.host.application_ready());

    // And over WebRTC on a fresh connection that is allowed the same way.
    pc.host.peer_left();
    pc.drain();
    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
    pc.command(DevicesCommand::AccessAllow(viewer_id()));
    pc.drain();
    let viewer = &mut pc.viewer;
    super::tests::webrtc_offer_and_binds(&mut pc.host, viewer);
}

#[test]
fn an_old_viewer_without_approval_v1_is_refused_and_never_let_in() {
    let mut pc = Pc::new(Access::Ask);
    let _ = pc.connect();
    let out = pc.caps(false, None);
    assert!(
        !out.asked(),
        "an app that cannot answer is not shown a popup"
    );
    let error = out
        .ctl
        .iter()
        .find(|message| message["type"] == "error")
        .expect("the viewer is told why");
    assert_eq!(error["code"], "cap-missing");
    assert!(out.parked);
    assert_eq!(pc.try_everything(), 0);
    assert!(pc.nothing_started());

    // One that never sends caps at all is held and ends at the deadline, never let in.
    let mut silent = Pc::new(Access::Ask);
    let _ = silent.connect();
    assert_eq!(silent.try_everything(), 0);
    silent
        .host
        .access_poll(Instant::now() + ASK_WINDOW + Duration::from_secs(1));
    assert!(silent.drain().parked);
    assert!(silent.nothing_started());
}

#[test]
fn deny_and_no_answer_end_the_request_and_the_device_cools_down() {
    let mut pc = Pc::new(Access::Ask);
    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
    pc.command(DevicesCommand::AccessDeny(viewer_id()));
    let out = pc.drain();
    let denied = out.approval("denied").expect("the viewer hears the denial");
    assert_eq!(denied["retryInSecs"], COOLDOWN.as_secs());
    assert!(out.parked && out.popup_closed());
    assert!(pc.nothing_started());

    // Trying again at once: answered with the same outcome, no new popup.
    let _ = pc.connect();
    let out = pc.caps(true, None);
    assert!(!out.asked());
    assert!(out.approval("denied").is_some());
    assert!(out.parked);

    // After the cool-down the owner is asked again; this time nobody answers.
    pc.host.gate.expire_cooldown();
    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
    pc.host
        .access_poll(Instant::now() + ASK_WINDOW + Duration::from_secs(1));
    let out = pc.drain();
    assert!(out.approval("timeout").is_some());
    assert!(out.parked && out.popup_closed());
    assert!(pc.nothing_started());
    // The same cool-down follows a timeout.
    let _ = pc.connect();
    let out = pc.caps(true, None);
    assert!(!out.asked());
    assert!(out.approval("timeout").is_some());
}

#[test]
fn cancel_or_a_lost_connection_closes_the_popup() {
    let mut pc = Pc::new(Access::Ask);
    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
    pc.say(json!({"type": "bye"}));
    assert!(pc.drain().popup_closed());

    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
    pc.host.peer_left();
    assert!(pc.drain().popup_closed());
    // An answer that arrives afterwards finds nothing to allow.
    pc.command(DevicesCommand::AccessAllow(viewer_id()));
    assert!(pc.nothing_started());
}

#[test]
fn a_dropped_session_resumes_once_but_a_new_one_is_asked() {
    let mut pc = Pc::new(Access::Ask);
    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
    pc.command(DevicesCommand::AccessAllow(viewer_id()));
    let token = pc.drain().approval("allowed").unwrap()["resume"]
        .as_str()
        .unwrap()
        .to_owned();

    // The connection drops and comes back with the token: not asked, and the token rotates.
    pc.host.peer_left();
    pc.drain();
    let _ = pc.connect();
    let out = pc.caps(true, Some(&token));
    assert!(!out.asked());
    let next = out.approval("allowed").unwrap()["resume"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(next, token);
    assert!(pc.host.gate.admitted());

    // The old token is spent; a connection without one is a new session.
    pc.host.peer_left();
    pc.drain();
    let _ = pc.connect();
    assert!(pc.caps(true, Some(&token)).asked());
    pc.host.peer_left();
    pc.drain();
    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
    pc.host.peer_left();
    pc.drain();

    // Leaving on purpose ends the token.
    let _ = pc.connect();
    pc.caps(true, None);
    pc.command(DevicesCommand::AccessAllow(viewer_id()));
    let token = pc.drain().approval("allowed").unwrap()["resume"]
        .as_str()
        .unwrap()
        .to_owned();
    pc.say(json!({"type": "bye"}));
    pc.drain();
    let _ = pc.connect();
    assert!(pc.caps(true, Some(&token)).asked());
    pc.command(DevicesCommand::AccessAllow(viewer_id()));
    let token = pc.drain().approval("allowed").unwrap()["resume"]
        .as_str()
        .unwrap()
        .to_owned();

    // After the window, or for another device or key, the token means nothing.
    pc.host.peer_left();
    pc.drain();
    let now = Instant::now();
    let late = now + RESUME_WINDOW + Duration::from_secs(1);
    let id = viewer_id();
    assert!(pc
        .host
        .gate
        .resume_matches(&id, &public_of_fixture(), &token, now));
    assert!(!pc
        .host
        .gate
        .resume_matches(&id, &public_of_fixture(), &token, late));
    assert!(!pc
        .host
        .gate
        .resume_matches("another-device", &public_of_fixture(), &token, now));
    assert!(!pc.host.gate.resume_matches(&id, "another-key", &token, now));
}

fn public_of_fixture() -> String {
    string(&fixture()["handshake"]["viewer"]["public"]).to_owned()
}

#[test]
fn an_open_device_connects_at_once_and_the_setting_applies_from_the_next_connection() {
    let mut pc = Pc::new(Access::Open);
    let out = pc.connect();
    assert!(!out.asked());
    let out = pc.caps(true, None);
    assert!(!out.asked());
    assert!(out
        .approval("allowed")
        .is_some_and(|m| m["resume"].is_null()));
    let epoch = fixture()["handshake"]["sessionEpoch"].clone();
    assert_eq!(pc.say(wss_start(&epoch, 4)).len(), 1);
    assert!(pc.host.application_ready());

    // Switching while connected does not cut the running session ...
    pc.command(DevicesCommand::SetAccess(viewer_id(), Access::Ask));
    pc.drain();
    assert!(pc.host.application_ready());
    // ... it was saved, and the next connection is asked.
    let saved = crate::trusted_devices::load(pc._scratch.list()).unwrap();
    assert_eq!(saved.get(&viewer_id()).unwrap().access, Access::Ask);
    pc.host.peer_left();
    pc.drain();
    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
}

#[test]
fn a_waiting_device_cannot_rename_itself_before_allow() {
    let mut pc = Pc::new(Access::Ask);
    let before = pc.host.trusted.get(&viewer_id()).unwrap().name.clone();
    let _ = pc.connect();
    pc.say(json!({"type": "caps", "caps": ["approval-v1"], "name": "Trusted Laptop"}));
    let out = pc.drain();
    // The popup shows the name as stored on the PC, not the one the device just sent.
    assert!(out.ui.iter().any(|event| matches!(
        event,
        DevicesEvent::AccessRequest { name, .. } if *name == before
    )));
    assert_eq!(pc.host.trusted.get(&viewer_id()).unwrap().name, before);
    // Later caps while waiting change nothing either.
    pc.say(json!({"type": "caps", "caps": ["client-logs-v1"], "name": "Other"}));
    assert_eq!(pc.host.trusted.get(&viewer_id()).unwrap().name, before);
    assert!(!pc
        .host
        .viewer_caps
        .iter()
        .any(|cap| cap == "client-logs-v1"));
    // Once the owner allowed it, its first caps count.
    pc.command(DevicesCommand::AccessAllow(viewer_id()));
    assert_eq!(
        pc.host.trusted.get(&viewer_id()).unwrap().name,
        "Trusted Laptop"
    );
}

#[test]
fn deny_no_answer_and_any_access_change_end_the_resume_token() {
    let allowed_token = |pc: &mut Pc| {
        let _ = pc.connect();
        assert!(pc.caps(true, None).asked());
        pc.command(DevicesCommand::AccessAllow(viewer_id()));
        let token = pc.drain().approval("allowed").unwrap()["resume"]
            .as_str()
            .unwrap()
            .to_owned();
        pc.host.peer_left();
        pc.drain();
        token
    };
    let mut pc = Pc::new(Access::Ask);

    // A switch of the setting, even to the same value, ends it.
    let token = allowed_token(&mut pc);
    pc.command(DevicesCommand::SetAccess(viewer_id(), Access::Ask));
    pc.drain();
    let _ = pc.connect();
    assert!(pc.caps(true, Some(&token)).asked(), "setting changed");
    pc.host.peer_left();
    pc.drain();

    // A Deny ends it: after the cool-down only a fresh popup and Allow lets the device in.
    let token = allowed_token(&mut pc);
    let _ = pc.connect();
    pc.say(json!({"type": "caps", "caps": ["approval-v1"]}));
    pc.drain();
    pc.command(DevicesCommand::AccessDeny(viewer_id()));
    pc.drain();
    pc.host.gate.expire_cooldown();
    let _ = pc.connect();
    assert!(pc.caps(true, Some(&token)).asked(), "after Deny");
    pc.host.peer_left();
    pc.drain();

    // So does no answer.
    let token = allowed_token(&mut pc);
    let _ = pc.connect();
    pc.say(json!({"type": "caps", "caps": ["approval-v1"]}));
    pc.drain();
    pc.host
        .access_poll(Instant::now() + ASK_WINDOW + Duration::from_secs(1));
    pc.drain();
    pc.host.gate.expire_cooldown();
    let _ = pc.connect();
    assert!(pc.caps(true, Some(&token)).asked(), "after no answer");
}
