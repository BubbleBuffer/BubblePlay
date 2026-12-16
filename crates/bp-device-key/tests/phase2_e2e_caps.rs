//! The capability rules of relay end-to-end sealing: a channel is sealed only when both sides
//! list its cap, and the peer's first `caps` message fixes them for the session.

#![cfg(feature = "phase2")]

use bp_device_key::phase2::{ChannelMode, SessionCaps, CAP_FILE, CAP_MEDIA};

#[test]
fn caps_are_fixed_by_the_first_message() {
    let local = [CAP_MEDIA, CAP_FILE];
    assert_eq!(
        ChannelMode::negotiate(&local, &[CAP_MEDIA], CAP_MEDIA),
        ChannelMode::Sealed
    );
    assert_eq!(
        ChannelMode::negotiate(&local, &[CAP_MEDIA], CAP_FILE),
        ChannelMode::Plain
    );
    assert_eq!(
        ChannelMode::negotiate(&[CAP_FILE], &local, CAP_MEDIA),
        ChannelMode::Plain
    );

    let mut caps = SessionCaps::new(&local);
    // Before the peer's caps nothing may be sent or accepted.
    assert_eq!(caps.mode(CAP_MEDIA), None);
    assert!(caps.set_peer(&[CAP_MEDIA]));
    assert_eq!(caps.mode(CAP_MEDIA), Some(ChannelMode::Sealed));
    // A later message can neither lower nor raise the caps.
    assert!(!caps.set_peer::<&str>(&[]));
    assert!(!caps.set_peer(&[CAP_FILE]));
    assert_eq!(caps.mode(CAP_MEDIA), Some(ChannelMode::Sealed));
    assert_eq!(caps.mode(CAP_FILE), Some(ChannelMode::Plain));
}
