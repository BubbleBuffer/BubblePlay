use super::*;

#[test]
fn lowercase_hex_sdp_fingerprints_bind_like_the_fixture() {
    // Decision 23: the SDPs as sent and received may print lowercase hex; both sides sign and
    // verify the normalised form, so the binds are the fixture's.
    let f = fixture();
    let hs = &f["handshake"];
    let dtls = &hs["dtls"];
    let mut session = established_session();
    let offer = format!(
        "v=0
a=fingerprint:{}
m=application 9 UDP/DTLS/SCTP
a=fingerprint:{}
",
        s(&dtls["viewer"]["localFingerprint"]).to_lowercase(),
        s(&dtls["viewer"]["localFingerprint"]),
    );
    assert!(session.webrtc_offer(&offer).expect("offer").is_empty());
    let answer = format!(
        "v=0
a=fingerprint:{}
",
        s(&dtls["pc"]["localFingerprint"]).to_lowercase()
    );
    assert!(session.webrtc_answer(&answer).expect("answer").is_empty());
    // The viewer's bind (over the uppercase fixture form) verifies.
    assert!(session
        .on_text(&hs["messages"]["authBind"].to_string())
        .expect("viewer bind")
        .is_empty());
    let events = session.dtls_connected().expect("bind");
    assert!(matches!(events.as_slice(), [Event::Send(_), Event::Bound]));
    assert_eq!(sent(&events)["signature"], dtls["pc"]["signature"]);
    assert!(session.media_ready());
}

#[test]
fn peer_joined_epoch_is_opaque_ascii() {
    assert_eq!(
        parse_peer_joined(
            r#"{"type":"peer-joined","mediaEpoch":"9007199254740993","pairing":false}"#
        )
        .expect("decimal"),
        peer("9007199254740993", false)
    );
    let hex = "0123456789abcdef0123456789abcdef";
    let line = format!(r#"{{"type":"peer-joined","mediaEpoch":"{hex}","pairing":true}}"#);
    assert_eq!(parse_peer_joined(&line).expect("hex"), peer(hex, true));
    let long = "a".repeat(MAX_EPOCH_LEN + 1);
    for bad in [
        r#"{"type":"peer-joined","mediaEpoch":12,"pairing":false}"#.to_owned(),
        r#"{"type":"peer-joined","mediaEpoch":"","pairing":false}"#.to_owned(),
        r#"{"type":"peer-joined","mediaEpoch":"a b","pairing":false}"#.to_owned(),
        r#"{"type":"peer-joined","mediaEpoch":"x","pairing":"no"}"#.to_owned(),
        r#"{"type":"hello-ok","mediaEpoch":"x","pairing":false}"#.to_owned(),
        format!(r#"{{"type":"peer-joined","mediaEpoch":"{long}","pairing":false}}"#),
    ] {
        assert!(parse_peer_joined(&bad).is_err(), "accepted {bad}");
    }
}
