//! The WSS media socket sealed end to end (docs/architecture/relay-e2ee.md): the app plays what
//! a host seals, refuses what it does not, and ends the session at the third refusal. The
//! per-check cases of `relay-e2ee-contract.json` are in `media_e2e.rs`.

use bp_device_key::phase2::{E2eKeys, MediaKind, MediaSealer, CAP_FILE, CAP_MEDIA};

use super::*;
use crate::net::media_e2e::REFUSED_TEXT;

const SALT: [u8; 32] = [0x42; 32];

fn sealed_host(media: Vec<Step>) -> Scenario {
    Scenario {
        pc_caps: Some(vec![
            "control-aead-v1".into(),
            "dtls-bind-v1".into(),
            CAP_MEDIA.into(),
        ]),
        ..scenario(EPOCH_A, media)
    }
}

fn aead_on(config: &mut NetConfig) {
    config.media_aead = true;
}

/// An open record, then the given messages sealed in order.
fn sealed(messages: Vec<Vec<u8>>) -> Step {
    Step::Sealed(Arc::new(move |keys: &E2eKeys| {
        let (mut sealer, open) = MediaSealer::new(keys, SALT).expect("sealer");
        let mut out = vec![open.to_vec()];
        for message in &messages {
            out.push(sealer.seal(MediaKind::Video, message).expect("seal"));
        }
        out
    }))
}

fn frame_event_payloads(events: &Receiver<NetEvent>, count: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while out.len() < count {
        if let NetEvent::Frame(frame) = next_event(events) {
            out.push(frame.data);
        }
    }
    out
}

/// With the cap on both sides the app opens the host's records and plays them. The stats row says
/// "End to end" only when the media is sealed and the files are agreed too; a host without either
/// cap keeps plain frames working, with the row saying the relay can read.
#[test]
fn sealed_media_plays_and_the_encryption_row_needs_files_sealed_too() {
    let frames = vec![
        frame(true, 7, 1, b"payload-1"),
        frame(false, 7, 2, b"payload-2"),
    ];
    let host = |caps: &[&str]| Scenario {
        pc_caps: Some(caps.iter().map(|c| c.to_string()).collect()),
        ..scenario(EPOCH_A, vec![sealed(frames.clone())])
    };
    let base = ["control-aead-v1", "dtls-bind-v1"];
    let both = [base[0], base[1], CAP_MEDIA, CAP_FILE];
    let media_only = [base[0], base[1], CAP_MEDIA];
    // Host caps, whether the app lists the file cap, and the row.
    let cases: [(&str, Option<Scenario>, bool, &str); 4] = [
        ("both caps", Some(host(&both)), true, "End to end"),
        (
            "host without the file cap",
            Some(host(&media_only)),
            true,
            "Relay can read",
        ),
        (
            "app without the file cap",
            Some(host(&both)),
            false,
            "Relay can read",
        ),
        ("old host", None, true, "Relay can read"),
    ];
    for (name, sealed_host, files, row) in cases {
        let scenarios = match sealed_host {
            Some(host) => vec![host],
            None => vec![scenario(EPOCH_A, vec![key(1)])],
        };
        let h = start_config(scenarios, timing(), 8, move |config: &mut NetConfig| {
            config.media_aead = true;
            config.file_aead = files;
        });
        assert_eq!(
            frame_event_payloads(&h.events, 1),
            vec![b"payload-1".to_vec()],
            "{name}"
        );
        assert_eq!(h.stats.encryption_label(), row, "{name}");
        h.finish().expect("clean stop");
    }
}

/// Sealed audio records are opened and handed to the audio decoder: the transport counts them
/// (`bpa1_delivered`, the "audio_delivered" of the stats report and the log line) and the decoder
/// receives them.
#[test]
fn sealed_audio_is_opened_and_handed_to_the_decoder() {
    let player = crate::audio::AudioPlayer::new(crate::audio::OutputMode::Fake).unwrap();
    let audio = player.handle();
    let records = Step::Sealed(Arc::new(|keys: &E2eKeys| {
        let (mut sealer, open) = MediaSealer::new(keys, SALT).expect("sealer");
        let mut out = vec![open.to_vec()];
        for seq in 0..3 {
            let packet = audio_packet(seq, seq == 0);
            out.push(sealer.seal(MediaKind::Audio, &packet).expect("seal"));
        }
        out
    }));
    let host = Scenario {
        host_present: true,
        ..sealed_host(vec![records])
    };
    let sink = audio.clone();
    let h = start_config(vec![host], timing(), 8, move |config: &mut NetConfig| {
        config.media_aead = true;
        config.audio = Some(sink);
    });
    wait_for(|| audio.stats().received == 3);
    assert_eq!(h.stats.snapshot().bpa1_delivered, 3);
    assert_eq!(h.stats.snapshot().bpa1_ignored, 0);
    h.finish().unwrap();
}

/// A sealed session refuses an unsealed frame and a record out of order: each closes the media
/// socket and the app reconnects, the third refusal ends the run with one plain error, and no
/// frame reaches the decoder. The log names the check and never the content.
#[test]
fn the_third_refusal_ends_the_session() {
    let plain_frame = frame(true, 7, 1, b"secret-picture");
    let reordered = Step::Sealed(Arc::new(|keys: &E2eKeys| {
        let (mut sealer, open) = MediaSealer::new(keys, SALT).expect("sealer");
        let first = sealer
            .seal(MediaKind::Video, &frame(true, 7, 1, b"secret-picture"))
            .expect("seal");
        let second = sealer
            .seal(MediaKind::Video, &frame(false, 7, 2, b"secret-picture"))
            .expect("seal");
        vec![open.to_vec(), second, first]
    }));
    // Connection 1 sends a plain frame, 2 a record out of order, 3 a plain frame again.
    let host = |media| Scenario {
        media_silent: true,
        ..sealed_host(media)
    };
    let mut h = start_config(
        vec![
            host(vec![sealed(vec![]), Step::Binary(plain_frame.clone())]),
            host(vec![reordered]),
            host(vec![Step::Binary(plain_frame)]),
        ],
        timing(),
        32,
        aead_on,
    );
    let error = h.join().expect_err("the third refusal ends the run");
    assert_eq!(error, NetError::DeviceKeys(REFUSED_TEXT.to_owned()));
    assert!(error.is_fatal());
    assert_eq!(h.stats.snapshot().attempts, 3);
    while let Ok(event) = h.events.try_recv() {
        assert!(
            !matches!(event, NetEvent::Frame(_)),
            "a refused frame played"
        );
    }
    let log = h.stats.log_lines().join("\n");
    for check in ["e2ee-plain", "e2ee-counter"] {
        assert!(log.contains(check), "{check} missing from the log: {log}");
    }
    assert!(!log.contains("secret-picture"), "{log}");
}

/// The host's first `caps` fixes the mode: a second `caps` that drops the cap does not make the
/// sealed socket accept plain frames.
#[test]
fn a_second_caps_message_does_not_change_the_mode() {
    let host = Scenario {
        pc_after_caps: vec![Step::Text(
            json!({"type": "caps", "caps": ["control-aead-v1", "dtls-bind-v1"]}).to_string(),
        )],
        // Time for the second `caps` to arrive before the plain frame does.
        media: vec![
            Step::Pause(Duration::from_millis(200)),
            sealed(vec![]),
            Step::Binary(frame(true, 7, 1, b"plain")),
        ],
        media_silent: true,
        ..sealed_host(vec![])
    };
    let mut h = start_config(vec![host], timing(), 8, aead_on);
    // Every connection refuses the plain frame: the run ends at the third.
    let error = h.join().expect_err("plain frames stay refused");
    assert_eq!(error, NetError::DeviceKeys(REFUSED_TEXT.to_owned()));
    assert_eq!(h.stats.snapshot().attempts, 3);
}
