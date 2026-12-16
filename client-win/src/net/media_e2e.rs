//! Relay end-to-end sealing of the WSS media socket, viewer side (docs/architecture/relay-e2ee.md).
//!
//! Every cryptographic step is a call into `bp_device_key::phase2`; this module only decides the
//! mode once, feeds the socket's messages to the crate's `MediaOpener` and counts refusals. In
//! sealed mode the first binary message must be the open record and every later one a record
//! that opens under that socket's key; nothing reaches the BPV4 or BPA1 parsers unopened.

use std::sync::{Arc, Mutex};

use bp_device_key::phase2::{
    ChannelMode, E2eError, E2eKeys, MediaOpener, SeenSalts, SessionCaps, CAP_FILE, CAP_MEDIA,
};

/// Whether this app lists `media-aead-v1` in its caps. Off until the whole path is released;
/// tests turn it on through `NetConfig::media_aead`.
pub const ANNOUNCE_MEDIA_AEAD: bool = false;

/// Whether this app lists `file-aead-v1` in its caps. Off until the whole path is released;
/// tests turn it on through `NetConfig::file_aead`.
pub const ANNOUNCE_FILE_AEAD: bool = false;

/// Refusals one session may take before it ends. Each earlier one closes the media socket and
/// the ordinary reconnect follows.
pub const MAX_REFUSALS: u32 = 3;

/// The plain error that ends a session after [`MAX_REFUSALS`] refusals.
pub const REFUSED_TEXT: &str = "The media from the relay failed its encryption checks";

/// The end-to-end state of one handshake: its keys, its caps and its media socket opener.
pub struct MediaE2e {
    keys: Arc<E2eKeys>,
    caps: SessionCaps,
    /// The salts this handshake's receivers have seen: media sockets and file transfers share it.
    seen: Arc<Mutex<SeenSalts>>,
    mode: ChannelMode,
    files: ChannelMode,
    opener: Option<MediaOpener>,
}

/// What a file transfer needs to seal or open its chunks: the handshake's keys and salt set.
/// Only a handshake whose peers both listed `file-aead-v1` hands one out.
#[derive(Clone)]
pub struct FileSeal {
    pub keys: Arc<E2eKeys>,
    seen: Arc<Mutex<SeenSalts>>,
}

impl FileSeal {
    /// Runs `open` with the session's seen-salts set.
    pub fn with_seen<T>(&self, open: impl FnOnce(&mut SeenSalts) -> T) -> T {
        open(&mut self.seen.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

impl MediaE2e {
    /// `local_caps` is what this side listed; `peer_caps` are the host's first `caps`. The mode
    /// is decided here, once.
    pub fn new(keys: E2eKeys, local_caps: &[&str], peer_caps: &[String]) -> Self {
        let mut caps = SessionCaps::new(local_caps);
        caps.set_peer(peer_caps);
        // Peer caps are set just above; an unknown mode would be sealed, never plain.
        let mode = caps.mode(CAP_MEDIA).unwrap_or(ChannelMode::Sealed);
        let files = caps.mode(CAP_FILE).unwrap_or(ChannelMode::Sealed);
        Self {
            keys: Arc::new(keys),
            caps,
            seen: Arc::new(Mutex::new(SeenSalts::new())),
            mode,
            files,
            opener: None,
        }
    }

    /// The file transfers' sealing state: `Some` only when both sides listed `file-aead-v1`,
    /// fixed with the first `caps` like the media mode.
    pub fn file_seal(&self) -> Option<FileSeal> {
        (self.files == ChannelMode::Sealed).then(|| FileSeal {
            keys: self.keys.clone(),
            seen: self.seen.clone(),
        })
    }

    pub fn sealed(&self) -> bool {
        self.mode == ChannelMode::Sealed
    }

    /// A later `caps` message from the host: the peer caps stay as the first one fixed them.
    pub fn later_caps(&mut self, peer_caps: &[String]) {
        self.caps.set_peer(peer_caps);
    }

    /// One binary message of the media socket. Plain mode hands it back as is. Sealed mode
    /// consumes the open record (`Ok(None)`), then returns the BPV4 or BPA1 message a record
    /// holds. An error ends the socket: the caller closes it.
    pub fn open(&mut self, message: Vec<u8>) -> Result<Option<Vec<u8>>, E2eError> {
        if self.mode == ChannelMode::Plain {
            return Ok(Some(message));
        }
        match &mut self.opener {
            // A sealed video or audio record before the open record is left over from the
            // previous socket of the host; without the salt it cannot be accepted, so it is
            // dropped without counting as a refusal.
            None if is_sealed_media_record(&message) => Ok(None),
            None => {
                let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
                self.opener = Some(MediaOpener::open_socket(&self.keys, &message, &mut seen)?);
                Ok(None)
            }
            Some(opener) => opener.open(&message).map(|(_, plain)| Some(plain)),
        }
    }

    /// A new media socket in the same session (the same salts stay refused).
    #[cfg(test)]
    pub fn new_socket(&mut self) {
        self.opener = None;
    }
}

/// A `BPE1` record of type 1 (video) or 2 (audio): not an open record, not plain.
fn is_sealed_media_record(message: &[u8]) -> bool {
    message.len() >= 16 && message.starts_with(b"BPE1") && matches!(message[4], 1 | 2)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use bp_device_key::phase2::EphemeralSecret;
    use serde_json::Value;

    const FIXTURE: &str = include_str!("../../../fixtures/relay-e2ee-contract.json");

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
            .collect()
    }

    pub(crate) struct Fixture {
        pub(crate) json: Value,
    }

    impl Fixture {
        pub(crate) fn load() -> Self {
            Self {
                json: serde_json::from_str(FIXTURE).expect("fixture JSON"),
            }
        }

        pub(crate) fn bytes(&self, path: &[&str]) -> Vec<u8> {
            let mut at = &self.json;
            for key in path {
                at = &at[*key];
            }
            unhex(at.as_str().expect("hex string"))
        }

        fn record(&self, index: usize) -> Vec<u8> {
            unhex(
                self.json["media"]["records"][index]["recordHex"]
                    .as_str()
                    .expect("record"),
            )
        }

        fn plain(&self, index: usize) -> Vec<u8> {
            unhex(
                self.json["media"]["records"][index]["plaintextHex"]
                    .as_str()
                    .expect("plaintext"),
            )
        }

        /// The viewer's side of the fixture handshake (the one `inputs` names), sealed or plain
        /// by the caps the host listed.
        pub(crate) fn session(&self, peer_caps: &[&str]) -> MediaE2e {
            use base64::engine::general_purpose::URL_SAFE_NO_PAD;
            use base64::Engine as _;
            let handshake = &super::super::phase2::test_pc::fixture()["handshake"];
            let hex32 = |text: &str| -> [u8; 32] { unhex(text).try_into().unwrap() };
            let private = hex32(handshake["viewer"]["ephemeralPrivateHex"].as_str().unwrap());
            let pc_ephemeral: [u8; 32] = URL_SAFE_NO_PAD
                .decode(handshake["pc"]["ephemeral"].as_str().unwrap())
                .unwrap()
                .try_into()
                .unwrap();
            let shared = EphemeralSecret::from_bytes(private)
                .diffie_hellman(&pc_ephemeral)
                .expect("shared secret");
            assert_eq!(
                shared.as_bytes().to_vec(),
                self.bytes(&["inputs", "sharedSecretHex"]),
                "the fixture inputs are this handshake"
            );
            let h = hex32(handshake["transcriptHashHex"].as_str().unwrap());
            let keys = E2eKeys::derive(&shared, &h).expect("keys");
            let peer: Vec<String> = peer_caps.iter().map(|cap| (*cap).to_owned()).collect();
            MediaE2e::new(keys, &[CAP_MEDIA, CAP_FILE], &peer)
        }
    }

    /// The refusal cases of `relay-e2ee-contract.json` that concern the media socket, as the
    /// app's opener sees them. Each lists the messages delivered; the check that must refuse
    /// is the last one, and everything before it must be accepted.
    #[test]
    fn the_media_socket_refuses_what_the_contract_says_it_refuses() {
        let fixture = Fixture::load();
        let open = fixture.bytes(&["media", "openRecordHex"]);
        let mut tampered = fixture.record(0);
        *tampered.last_mut().unwrap() ^= 1;
        let mut moved_counter = fixture.record(0);
        moved_counter[15] = 1;
        let mut wrong_channel = fixture.record(1);
        wrong_channel[4] = 1;
        let cases: Vec<(&str, Vec<Vec<u8>>, &str)> = vec![
            ("tampered", vec![open.clone(), tampered], "e2ee-open"),
            ("tampered-prefix", vec![open.clone(), moved_counter], "e2ee-counter"),
            (
                "replayed",
                vec![open.clone(), fixture.record(0), fixture.record(1), fixture.record(0)],
                "e2ee-counter",
            ),
            (
                "reordered",
                vec![open.clone(), fixture.record(2)],
                "e2ee-counter",
            ),
            (
                "plain-when-agreed",
                vec![open.clone(), fixture.plain(0)],
                "e2ee-plain",
            ),
            (
                "plain-before-the-open-record",
                vec![fixture.plain(0)],
                "e2ee-plain",
            ),
            (
                "second-open",
                vec![open.clone(), fixture.record(0), open.clone()],
                "e2ee-open",
            ),
            ("wrong-channel", vec![open.clone(), wrong_channel], "e2ee-open"),
        ];
        for (name, messages, check) in cases {
            let mut session = fixture.session(&[CAP_MEDIA]);
            assert!(session.sealed(), "{name}");
            let (last, before) = messages.split_last().unwrap();
            for message in before {
                assert!(session.open(message.clone()).is_ok(), "{name}: setup");
            }
            let error = session.open(last.clone()).expect_err(name);
            assert_eq!(error.log_name(), check, "{name}");
            // The opener is dead: not even a good record opens after a refusal.
            // (Before the open record there is no opener yet; the caller closes that socket.)
            if !name.contains("before-the-open") {
                assert!(session.open(fixture.record(0)).is_err(), "{name}: closed");
            }
        }

        // The good path: the open record opens nothing, each record opens to its message.
        // Sealed records that arrive before the open record are dropped without a refusal.
        let mut session = fixture.session(&[CAP_MEDIA]);
        assert_eq!(session.open(fixture.record(0)), Ok(None));
        assert_eq!(session.open(fixture.record(1)), Ok(None));
        assert_eq!(session.open(open.clone()), Ok(None));
        for index in 0..3 {
            assert_eq!(
                session.open(fixture.record(index)),
                Ok(Some(fixture.plain(index)))
            );
        }

        // The same salt on a second media socket of the session is refused.
        session.new_socket();
        assert_eq!(
            session.open(open).expect_err("salt-reused").log_name(),
            "e2ee-salt"
        );
    }

    /// The mode is fixed by the host's first caps: a later `caps` can neither lower nor raise
    /// it, and a host without the cap keeps plain frames working.
    #[test]
    fn the_first_caps_fix_the_mode() {
        let fixture = Fixture::load();
        let mut sealed = fixture.session(&[CAP_MEDIA]);
        sealed.later_caps(&[]);
        assert!(sealed.sealed(), "caps-lowered");
        assert!(sealed
            .open(fixture.plain(0))
            .expect_err("plain after a lowered caps")
            .log_name()
            .contains("plain"));

        let mut plain = fixture.session(&[]);
        plain.later_caps(&[CAP_MEDIA.to_owned()]);
        assert!(!plain.sealed(), "a later caps does not raise it");
        assert_eq!(plain.open(fixture.plain(0)), Ok(Some(fixture.plain(0))));
    }
}
