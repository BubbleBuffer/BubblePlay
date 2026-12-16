use super::*;

#[test]
fn cursor_resumes_after_a_reconnect_and_a_resent_batch_is_not_stored_twice() {
    let scratch = Scratch::new();
    let logs = scratch.0.join("logs");
    let mut host = logs_controller(&scratch.list(), &logs);
    for round in 0..2 {
        handshake(&mut host);
        let mut pc = pc_opener();
        open_ctl(&mut pc, &host.take_effects());
        let mut viewer = viewer_sealer();
        host.receive(&ctl_json(
            &mut viewer,
            json!({"type":"caps","caps":["client-logs-v1"]}),
        ))
        .unwrap();
        let state = poll_ctl(&mut host, &mut pc, 1);
        if round == 0 {
            assert_eq!(state[0]["cursors"], json!({}));
        } else {
            assert_eq!(
                state[0]["cursors"],
                json!({"app-android-core": "2026-11-02T13:45:13.001Z#000044"})
            );
        }
        host.receive(&ctl_json(&mut viewer, upload_message("logs-batch")))
            .unwrap();
        let ack = poll_ctl(&mut host, &mut pc, 1);
        assert_eq!(ack[0], upload_message("logs-ack-ok"));
        host.peer_left();
        host.take_effects();
    }
    let stored = std::fs::read_to_string(
        logs.join("clients")
            .join(viewer_id())
            .join("2026-11-02.jsonl"),
    )
    .unwrap();
    assert_eq!(
        stored.lines().count(),
        2,
        "the resent batch was not written again"
    );
}

#[test]
fn upload_messages_without_the_capability_or_authentication_are_dropped() {
    let scratch = Scratch::new();
    let logs = scratch.0.join("logs");
    let mut host = logs_controller(&scratch.list(), &logs);

    // No authenticated session at all.
    let log = captured_logs(|| {
        host.upload_message("logs-batch", &upload_message("logs-batch").to_string());
    });
    assert!(
        log.contains("client log message before authentication"),
        "{log}"
    );
    assert!(host.take_effects().is_empty());

    // Authenticated, but the viewer never offered client-logs-v1.
    handshake(&mut host);
    let mut pc = pc_opener();
    open_ctl(&mut pc, &host.take_effects());
    let mut viewer = viewer_sealer();
    host.receive(&ctl_json(&mut viewer, json!({"type":"caps","caps":[]})))
        .unwrap();
    for name in ["logs-batch", "feedback-begin"] {
        assert!(host
            .receive(&ctl_json(&mut viewer, upload_message(name)))
            .unwrap()
            .is_empty());
    }
    std::thread::sleep(Duration::from_millis(100));
    host.poll().unwrap();
    assert!(host.take_effects().is_empty(), "nothing is answered");
    assert!(!logs.join("clients").join(viewer_id()).exists());
    assert!(std::fs::read_dir(logs.join("feedback"))
        .unwrap()
        .next()
        .is_none());
    assert_eq!(host.upload.as_ref().unwrap().ignored(), 2);

    // A pairing viewer has no ctl and no upload.
    let scratch2 = Scratch::new();
    let (mut pairing_host, _ui) = controller(&scratch2.list(), false);
    begin_pair(&mut pairing_host);
    let log = captured_logs(|| {
        pairing_host.upload_message("logs-batch", &upload_message("logs-batch").to_string());
    });
    assert!(
        log.contains("client log message before authentication"),
        "{log}"
    );
}

#[test]
fn a_new_viewer_does_not_receive_answers_meant_for_the_previous_one() {
    let scratch = Scratch::new();
    let mut host = logs_controller(&scratch.list(), &scratch.0.join("logs"));
    handshake(&mut host);
    let mut pc = pc_opener();
    open_ctl(&mut pc, &host.take_effects());
    let mut viewer = viewer_sealer();
    host.receive(&ctl_json(
        &mut viewer,
        json!({"type":"caps","caps":["client-logs-v1"]}),
    ))
    .unwrap();
    // The viewer leaves before the worker's logs-state is polled.
    host.peer_left();
    host.take_effects();
    std::thread::sleep(Duration::from_millis(100));
    host.poll().unwrap();
    assert!(host.take_effects().is_empty());
}
