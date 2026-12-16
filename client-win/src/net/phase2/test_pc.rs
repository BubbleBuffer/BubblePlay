use super::*;

pub const FIXTURE: &str = include_str!("../../../../fixtures/device-keys-contract.json");

pub fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("fixture JSON")
}

fn hex32(text: &str) -> [u8; 32] {
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect();
    bytes.try_into().expect("32 bytes")
}

pub fn fixture_hex32(path: &[&str]) -> [u8; 32] {
    let mut value = fixture();
    for key in path {
        value = value[*key].take();
    }
    hex32(value.as_str().expect("hex string"))
}

pub fn fixture_b64_32(path: &[&str]) -> [u8; 32] {
    let mut value = fixture();
    for key in path {
        value = value[*key].take();
    }
    decode_fixed(value.as_str()).expect("32 bytes of base64url")
}

/// The fixture PC: its ID and pinned public key.
pub fn fixture_pc() -> (DeviceId, [u8; 32]) {
    let identity = pc_identity();
    (identity.id(), identity.public_key())
}

pub fn pc_identity() -> DeviceIdentity {
    DeviceIdentity::from_seed(&fixture_hex32(&["handshake", "pc", "seedHex"]))
}

/// The fixture viewer's handshake inputs (nonce and ephemeral secret).
pub fn viewer_inputs() -> ([u8; 32], EphemeralSecret) {
    (
        fixture_b64_32(&["handshake", "viewer", "nonce"]),
        EphemeralSecret::from_bytes(fixture_hex32(&[
            "handshake",
            "viewer",
            "ephemeralPrivateHex",
        ])),
    )
}

/// What the PC learned from a valid `auth-hello`.
pub struct PcSession {
    pub h: [u8; 32],
    pub viewer_public: [u8; 32],
    pub pc_signature: [u8; 64],
    pub ctl: Ctl,
    /// The same relay end-to-end keys the viewer derives.
    pub e2e: std::sync::Arc<E2eKeys>,
}

/// Answers an `auth-hello` with `auth-host` (fixture PC nonce and ephemeral); `None` when the
/// hello is malformed.
pub fn answer(
    auth_hello: &str,
    relay_origin: &str,
    epoch: &str,
) -> Option<(String, PcSession)> {
    let hello = exact_object(
        auth_hello,
        "auth-hello",
        &["type", "id", "public", "nonce", "ephemeral", "caps"],
    )?;
    let field = |name: &str| hello.get(name).and_then(Value::as_str);
    let viewer_id = DeviceId::parse(field("id")?).ok()?;
    let viewer_public: [u8; 32] = decode_fixed(field("public"))?;
    let viewer_nonce: [u8; 32] = decode_fixed(field("nonce"))?;
    let viewer_ephemeral: [u8; 32] = decode_fixed(field("ephemeral"))?;
    let pc = pc_identity();
    let pc_nonce = fixture_b64_32(&["handshake", "pc", "nonce"]);
    let ephemeral =
        EphemeralSecret::from_bytes(fixture_hex32(&["handshake", "pc", "ephemeralPrivateHex"]));
    let pc_ephemeral = ephemeral.public_key();
    let h = Transcript {
        relay_origin,
        epoch,
        viewer_id,
        viewer_public,
        pc_id: pc.id(),
        pc_public: pc.public_key(),
        viewer_nonce,
        pc_nonce,
        viewer_ephemeral,
        pc_ephemeral,
    }
    .hash();
    let pc_signature = p2::sign_auth_host(&pc, &h);
    let shared = ephemeral.diffie_hellman(&viewer_ephemeral).ok()?;
    let (sealer, opener) = CtlKeys::derive(&shared, &h).channel(Side::Pc);
    let e2e = std::sync::Arc::new(E2eKeys::derive(&shared, &h).ok()?);
    let host = json!({
        "type": "auth-host",
        "id": pc.id().to_string(),
        "public": pc.public_b64(),
        "nonce": b64(&pc_nonce),
        "ephemeral": b64(&pc_ephemeral),
        "signature": b64(&pc_signature),
    })
    .to_string();
    Some((
        host,
        PcSession {
            h,
            viewer_public,
            pc_signature,
            ctl: Ctl::new(sealer, opener),
            e2e,
        },
    ))
}

impl PcSession {
    /// Checks the viewer's `auth-finish`.
    pub fn finish_ok(&self, text: &str) -> bool {
        exact_object(text, "auth-finish", &["type", "signature"])
            .and_then(|o| decode_fixed::<64>(o.get("signature").and_then(Value::as_str)))
            .is_some_and(|signature| {
                p2::verify_auth_finish(
                    &self.viewer_public,
                    &self.h,
                    &self.pc_signature,
                    &signature,
                )
                .is_ok()
            })
    }

    /// The PC's `pair-proof` for `code`.
    pub fn pair_proof(&self, code: &PairingCode) -> String {
        let mac = code.pair_key().mac(Side::Pc, &self.h);
        json!({"type": "pair-proof", "mac": b64(&mac)}).to_string()
    }

    /// The PC's `auth-bind` over its own fingerprint order (its own first).
    pub fn bind(&self, local: &str, remote: &str) -> String {
        let signature = p2::sign_auth_bind(&pc_identity(), &self.h, local, remote)
            .expect("valid fingerprints");
        json!({"type": "auth-bind", "signature": b64(&signature)}).to_string()
    }
}
