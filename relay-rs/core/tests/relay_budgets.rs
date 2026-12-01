//! The relay's authentication and upgrade budgets: the per-prefix upgrade rate, the proof deadline
//! checked before any tick, and the shared token-failure allowance.

mod relay_harness;

use bp_relay_core::{Action, Route};
use relay_harness::*;
use serde_json::json;

fn refused() -> Option<(u16, String)> {
    Some((1008, "invalid hello".to_owned()))
}

#[test]
fn upgrades_are_limited_to_thirty_per_minute_before_acceptance() {
    let mut h = Harness::new();
    for _ in 0..30 {
        let id = h.upgrade(req(Route::HostVersionWs, None, None, false));
        h.close(id);
    }
    assert!(
        h.try_upgrade(req(Route::HostVersionWs, None, None, false))
            .is_err()
    );
    h.advance(59_999);
    assert!(
        h.try_upgrade(req(Route::HostVersionWs, None, None, false))
            .is_err()
    );
    h.advance(1);
    assert!(
        h.try_upgrade(req(Route::HostVersionWs, None, None, false))
            .is_ok()
    );
}

#[test]
fn proof_deadline_is_enforced_even_before_tick() {
    let mut h = Harness::new();
    let a = identity(1);
    let (id, challenge) = h.host_hello(&a, Some(TOKEN));
    let nonce = challenge_nonce(&challenge, id).unwrap();
    h.now += 10_000;
    let out = h.text(id, &proof_msg(&a, ORIGIN, &nonce));
    assert_eq!(closed(&out, id), refused());
    assert!(h.relay.pcs().records.is_empty());
}

#[test]
fn standalone_token_failures_are_limited_without_blocking_registered_host_proofs() {
    let mut h = Harness::new();
    let a = identity(1);
    h.register_host(&a, Some(TOKEN));
    for _ in 0..5 {
        let (id, out) = h.host_hello(&a, Some("wrong"));
        assert_eq!(closed(&out, id), refused());
        h.close(id);
    }
    let (id, out) = h.host_hello(&a, Some(TOKEN));
    assert_eq!(closed(&out, id), refused());
    let (_, out) = h.register_host(&a, None);
    assert!(
        out.iter()
            .any(|a| matches!(a, Action::SendText(_, text) if text.contains("hello-ok")))
    );
    h.advance(600_000);
    let (id, out) = h.host_hello(&a, Some(TOKEN));
    assert!(challenge_nonce(&out, id).is_some());
}

#[test]
fn hello_bad_token_consumes_the_same_gate_budget_as_http_failures() {
    use bp_relay_core::gate::{
        DEFAULT_AUTH_FAILURE_RATE, DEFAULT_NTFY_RATE, Gate, GateConfig, GateSnapshot,
    };
    let mut h = Harness::new();
    let mut gate = Gate::new(
        GateConfig {
            public_origin: ORIGIN.to_owned(),
            approval_ttl_secs: 90,
            ntfy: None,
            ntfy_rate: DEFAULT_NTFY_RATE,
            auth_failure_rate: DEFAULT_AUTH_FAILURE_RATE,
        },
        GateSnapshot::default(),
        h.now,
    )
    .unwrap();
    // Four HTTP authentication failures leave exactly one WebSocket failure.
    for _ in 0..4 {
        gate.record_auth_failure(h.client, h.now);
    }
    let id = h.upgrade(req(Route::HostVersionWs, None, None, false));
    let out = h.relay.on_text_with_gate(
        id,
        r#"{"type":"hello","role":"version-probe","token":"wrong"}"#,
        h.now,
        &mut h.rng,
        &mut gate,
    );
    assert_eq!(closed(&out, id), refused());
    assert!(!gate.auth_allowed(h.client, h.now));
    let id = h.upgrade(req(Route::HostVersionWs, None, None, false));
    let out = h.relay.on_text_with_gate(
        id,
        &json!({"type":"hello","role":"version-probe","token":TOKEN}).to_string(),
        h.now,
        &mut h.rng,
        &mut gate,
    );
    assert_eq!(closed(&out, id), refused());
    h.client = "203.0.113.1".parse().unwrap();
    let id = h.upgrade(req(Route::HostVersionWs, None, None, false));
    let out = h.relay.on_text_with_gate(
        id,
        &json!({"type":"hello","role":"version-probe","token":TOKEN}).to_string(),
        h.now,
        &mut h.rng,
        &mut gate,
    );
    hello_ok(&out, id);
}
