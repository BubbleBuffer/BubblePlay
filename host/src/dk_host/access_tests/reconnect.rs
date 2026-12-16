//! The PC's own connection to the relay drops (a relay restart) and a new `HostProtocol` takes
//! over: what the owner allowed keeps counting, and nothing is asked twice without a reason.

use std::time::Duration;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::json;

use super::super::tests::{fixture, hex32, joined, string, ORIGIN};
use super::{Access, DevicesCommand, DevicesEvent, HostProtocol, Pc};
use crate::dk_session::{Randomness, SessionError};

/// The fixed nonce and key of the handshake fixture, as the other host tests use them.
struct FixtureRandom;

impl Randomness for FixtureRandom {
    fn nonce(&mut self) -> Result<[u8; 32], SessionError> {
        let bytes = URL_SAFE_NO_PAD
            .decode(string(&fixture()["handshake"]["pc"]["nonce"]))
            .unwrap();
        Ok(bytes.try_into().unwrap())
    }
    fn ephemeral(&mut self) -> Result<[u8; 32], SessionError> {
        Ok(hex32(&fixture()["handshake"]["pc"]["ephemeralPrivateHex"]))
    }
}

impl Pc {
    /// The relay connection drops and a new one is made: a new `HostProtocol` on the same list
    /// and the same UI channels, as `Signaling::connect_phase2` does.
    fn relay_reconnects(&mut self) {
        let ui = self.host.ui.clone();
        // The old one is gone before the new one opens, as in `serve`.
        let placeholder = super::controller(&self._scratch.list(), false).0;
        drop(std::mem::replace(&mut self.host, placeholder));
        let f = fixture();
        let trusted = crate::trusted_devices::load(self._scratch.list()).unwrap();
        let next = HostProtocol::with_store(
            bp_device_key::DeviceIdentity::from_seed(&hex32(&f["handshake"]["pc"]["seedHex"])),
            ORIGIN,
            ui,
            trusted,
            Box::new(FixtureRandom),
        )
        .unwrap();
        self.host = next;
    }

    fn allowed(&mut self) -> String {
        let _ = self.connect();
        assert!(self.caps(true, None).asked());
        self.command(DevicesCommand::AccessAllow(super::viewer_id()));
        let out = self.drain();
        out.approval("allowed").unwrap()["resume"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

struct Case {
    name: &'static str,
    /// While the PC is still connected to the relay.
    before: fn(&mut Pc),
    /// After the reconnect, before the viewer comes back.
    after: fn(&mut Pc),
    token: fn(&str) -> String,
    asked: bool,
}

fn nothing(_: &mut Pc) {}
fn same(token: &str) -> String {
    token.to_owned()
}
fn queue(pc: &mut Pc, command: DevicesCommand) {
    pc.ui.commands.send(command).unwrap();
}

#[test]
fn a_reconnect_of_the_pc_keeps_the_approval_under_the_same_limits() {
    let cases = [
        Case {
            name: "within the limit",
            before: nothing,
            after: |pc| pc.host.gate.age_resume(Duration::from_secs(40)),
            token: same,
            asked: false,
        },
        Case {
            name: "after the limit",
            before: nothing,
            after: |pc| pc.host.gate.age_resume(Duration::from_secs(61)),
            token: same,
            asked: true,
        },
        Case {
            name: "a second cut does not restart the clock",
            before: nothing,
            after: |pc| {
                pc.host.gate.age_resume(Duration::from_secs(40));
                pc.relay_reconnects();
                pc.host.gate.age_resume(Duration::from_secs(30));
            },
            token: same,
            asked: true,
        },
        Case {
            name: "a wrong token",
            before: nothing,
            after: nothing,
            token: |_| "not-the-token".to_owned(),
            asked: true,
        },
        Case {
            name: "the viewer left on purpose",
            before: |pc| {
                pc.say(json!({"type": "bye"}));
                pc.drain();
            },
            after: nothing,
            token: same,
            asked: true,
        },
        Case {
            name: "the setting changed while the relay was away",
            before: |pc| {
                queue(
                    pc,
                    DevicesCommand::SetAccess(super::viewer_id(), Access::Ask),
                )
            },
            after: |pc| pc.host.poll().unwrap(),
            token: same,
            asked: true,
        },
    ];
    for case in cases {
        let mut pc = Pc::new(Access::Ask);
        let token = pc.allowed();
        (case.before)(&mut pc);
        pc.relay_reconnects();
        (case.after)(&mut pc);
        let _ = pc.connect();
        let out = pc.caps(true, Some(&(case.token)(&token)));
        assert_eq!(out.asked(), case.asked, "{}", case.name);
        if case.asked {
            assert!(
                !pc.host.gate.admitted() && pc.nothing_started(),
                "{}",
                case.name
            );
        } else {
            let next = out.approval("allowed").expect(case.name)["resume"].as_str();
            assert!(next.is_some_and(|next| next != token), "{}", case.name);
            assert!(pc.host.gate.admitted(), "{}", case.name);
        }
    }
}

#[test]
fn a_device_revoked_while_the_relay_was_away_is_not_let_back_in() {
    let mut pc = Pc::new(Access::Ask);
    pc.allowed();
    queue(&mut pc, DevicesCommand::Revoke(super::viewer_id()));
    pc.relay_reconnects();
    pc.host.poll().unwrap();
    pc.drain();
    let f = fixture();
    let _ = pc.host.peer_joined(&joined(false));
    for name in ["authHello", "authFinish"] {
        let _ = pc
            .host
            .receive(&f["handshake"]["messages"][name].to_string());
    }
    assert!(!pc.host.gate.admitted() && pc.nothing_started());
}

#[test]
fn the_cool_down_and_an_unanswered_popup_across_a_reconnect() {
    // The cool-down outlives the cut, so a relay cut cannot bring the popup up again and again.
    let mut pc = Pc::new(Access::Ask);
    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
    pc.command(DevicesCommand::AccessDeny(super::viewer_id()));
    pc.drain();
    pc.relay_reconnects();
    let _ = pc.connect();
    let out = pc.caps(true, None);
    assert!(!out.asked() && out.approval("denied").is_some());

    // A request nobody answered ends with the connection: its popup closes and it is asked anew.
    let mut pc = Pc::new(Access::Ask);
    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
    pc.relay_reconnects();
    assert!(pc
        .ui
        .events
        .try_iter()
        .any(|event| matches!(event, DevicesEvent::AccessEnded { .. })));
    let _ = pc.connect();
    assert!(pc.caps(true, None).asked());
}
