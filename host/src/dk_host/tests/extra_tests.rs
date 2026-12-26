use super::*;

#[test]
fn logs_state_batch_ack_and_feedback_round_trip_over_the_sealed_channel() {
    let scratch = Scratch::new();
    let logs = scratch.0.join("logs");
    let mut host = logs_controller(&scratch.list(), &logs);
    // Only the handshake: no transport latch yet, uploads work for any authenticated viewer.
    handshake(&mut host);
    let mut pc = pc_opener();
    open_ctl(&mut pc, &host.take_effects());
    let mut viewer = viewer_sealer();

    // The viewer advertises the cap in its ctl caps; logs-state follows.
    host.receive(&ctl_json(
        &mut viewer,
        json!({"type":"caps","caps":["control-aead-v1","client-logs-v1"],"name":"Phone"}),
    ))
    .unwrap();
    host.take_effects();
    let state = poll_ctl(&mut host, &mut pc, 1);
    assert_eq!(state[0]["type"], "logs-state");
    assert_eq!(state[0]["cursors"], json!({}));
    assert_eq!(
        state[0]["limits"],
        upload_message("logs-state")["limits"],
        "limits are the contract's"
    );

    // The fixture batch is stored under the authenticated device id and acked.
    let batch = upload_message("logs-batch");
    assert!(host
        .receive(&ctl_json(&mut viewer, batch.clone()))
        .unwrap()
        .is_empty());
    let ack = poll_ctl(&mut host, &mut pc, 1);
    assert_eq!(ack[0], upload_message("logs-ack-ok"));
    let stored = std::fs::read_to_string(
        logs.join("clients")
            .join(viewer_id())
            .join("2026-11-02.jsonl"),
    )
    .unwrap();
    assert_eq!(stored.lines().count(), 2);
    assert!(stored.contains(&format!("\"device\":\"{}\"", viewer_id())));

    // Feedback: begin, chunk, and an ack only once the file is on disk.
    let mut begin = upload_message("feedback-begin");
    let png: Vec<u8> = [
        &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..],
        &[7; 12][..],
    ]
    .concat();
    begin["pngBytes"] = json!(png.len());
    host.receive(&ctl_json(&mut viewer, begin)).unwrap();
    let mut chunk = upload_message("feedback-chunk");
    chunk["data"] = json!(base64::engine::general_purpose::STANDARD.encode(&png));
    host.receive(&ctl_json(&mut viewer, chunk)).unwrap();
    let ack = poll_ctl(&mut host, &mut pc, 1);
    assert_eq!(ack[0], upload_message("feedback-ack-ok"));
    let saved: Vec<_> = std::fs::read_dir(logs.join("feedback"))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(saved.len(), 2, "{saved:?}");
    assert!(saved
        .iter()
        .all(|name| name.contains(&format!("-{}.", viewer_id()))));
    assert!(
        !host.application_ready(),
        "uploads did not latch a transport"
    );
}

#[test]
fn viewer_capabilities_are_known_only_for_the_authenticated_viewer_that_sent_them() {
    let scratch = Scratch::new();
    let logs = scratch.0.join("logs");
    let mut host = logs_controller(&scratch.list(), &logs);
    let cap = crate::monitor_previews::CAPABILITY;
    assert!(!host.viewer_has_cap(cap), "no session yet");
    handshake(&mut host);
    let mut pc = pc_opener();
    open_ctl(&mut pc, &host.take_effects());
    let mut viewer = viewer_sealer();
    assert!(!host.viewer_has_cap(cap), "the viewer did not offer it");
    host.receive(&ctl_json(
        &mut viewer,
        json!({"type":"caps","caps":["monitor-previews-v1"]}),
    ))
    .unwrap();
    assert!(host.viewer_has_cap(cap));
    assert!(!host.viewer_has_cap("something-else"));
    host.peer_left();
    host.take_effects();
    assert!(!host.viewer_has_cap(cap), "gone with the session");
    handshake(&mut host);
    assert!(!host.viewer_has_cap(cap), "a new viewer starts without it");
}

#[test]
fn host_advertises_client_logs_v1_only_when_the_upload_is_available() {
    let scratch = Scratch::new();
    let mut host = logs_controller(&scratch.list(), &scratch.0.join("logs"));
    handshake(&mut host);
    let mut opener = pc_opener();
    let messages = open_ctl(&mut opener, &host.take_effects());
    assert_eq!(
        messages[0],
        json!({"type":"caps","caps":["control-aead-v1","dtls-bind-v1","client-logs-v1","monitor-previews-v1","window-list-v1","approval-v1","media-aead-v1","file-aead-v1"]})
    );
    // Without the upload the cap is absent, as before.
    let scratch2 = Scratch::new();
    let (mut plain, _) = controller(&scratch2.list(), true);
    handshake(&mut plain);
    let messages = open_ctl(&mut pc_opener(), &plain.take_effects());
    assert_eq!(
        messages[0],
        json!({"type":"caps","caps":["control-aead-v1","dtls-bind-v1","monitor-previews-v1","window-list-v1","approval-v1"]})
    );
}
