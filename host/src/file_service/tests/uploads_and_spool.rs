use super::*;

#[test]
fn failed_or_cancelled_uploads_leave_no_partial_file() {
    let dir = scratch("partial");
    let shared = Mutex::new(Shared {
        epoch: None,
        generation: 0,
        rate_cap_bps: 0,
        offer: None,
        pending_batch: None,
        auth: Authorizations::default(),
        outbox: FileOutbox::default(),
        own_clipboard_seq: None,
        stats: FileStats::default(),
        connected: false,
        wire: sealed::Wire::Plain,
    });
    let config = FileServiceConfig {
        downloads_dir: dir.clone(),
        sendto_dir: None,
        clipboard: false,
    };
    let bound = Bound {
        epoch: "e".into(),
        generation: 0,
    };
    // Cancel mid-file.
    let mut session = Session::new(config.clone(), bound);
    session.receiving = Some(receiving(&dir, "a.bin", 10));
    let partial = session.receiving.as_ref().unwrap().partial.clone();
    assert!(partial.exists());
    session.fail_upload(None, 7, "cancelled", &shared);
    assert!(!partial.exists());
    // Socket drop.
    session.receiving = Some(receiving(&dir, "b.bin", 10));
    let partial = session.receiving.as_ref().unwrap().partial.clone();
    session.abort_all("socket-closed");
    assert!(!partial.exists());
    assert_eq!(lock(&shared).stats.uploads_failed, 1);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn spool_requests_become_file_offers_and_replace_each_other() {
    let dir = scratch("spool");
    let files = scratch("spool-files");
    let a = files.join("a.txt");
    let b = files.join("b.bin");
    fs::write(&a, b"aaa").unwrap();
    fs::write(&b, b"bb").unwrap();
    let sub = files.join("folder");
    fs::create_dir_all(&sub).unwrap();
    let shared = Mutex::new(Shared {
        epoch: Some("e".into()),
        generation: 1,
        rate_cap_bps: 0,
        offer: None,
        pending_batch: None,
        auth: Authorizations::default(),
        outbox: FileOutbox::default(),
        own_clipboard_seq: None,
        stats: FileStats::default(),
        connected: false,
        wire: sealed::Wire::Plain,
    });
    write_spool_request(&dir, &[a.clone(), sub.clone(), b.clone()]).unwrap();
    poll_spool(&shared, &dir);
    assert_eq!(
        fs::read_dir(&dir).unwrap().count(),
        0,
        "spool files are consumed"
    );
    let first: serde_json::Value = serde_json::from_str(&lock(&shared).outbox.signals[0]).unwrap();
    assert_eq!(first["source"], "sendto");
    let first_id = first["offerId"].as_str().unwrap().to_owned();
    assert!(valid_id128(&first_id));
    assert_eq!(
        first["items"].as_array().unwrap().len(),
        2,
        "folders are skipped"
    );
    assert_eq!(first["items"][0]["name"], "a.txt");
    assert_eq!(first["items"][0]["size"], 3);
    // The sealed offer carries the hash, type and time the viewer verifies a download against.
    assert_eq!(
        first["items"][0]["sha256"],
        "9834876dcfb05cb167a5c24953eba58c4ac89b1adf57f28f2f9d09af107ee8f0"
    );
    assert_eq!(first["items"][0]["mime"], "text/plain");
    assert!(first["items"][0]["mtimeMs"].as_u64().unwrap() > 0);
    // A new request replaces the offer; an empty one withdraws it.
    write_spool_request(&dir, std::slice::from_ref(&b)).unwrap();
    poll_spool(&shared, &dir);
    publish_offer(&shared, "clipboard", Vec::new());
    let state = lock(&shared);
    let messages: Vec<serde_json::Value> = state
        .outbox
        .signals
        .iter()
        .map(|text| serde_json::from_str(text).unwrap())
        .collect();
    assert_eq!(messages.len(), 3);
    let second_id = messages[1]["offerId"].as_str().unwrap();
    assert!(valid_id128(second_id));
    assert_ne!(second_id, first_id, "every offer gets a fresh random id");
    assert_eq!(messages[1]["items"].as_array().unwrap().len(), 1);
    assert_eq!(messages[2]["items"].as_array().unwrap().len(), 0);
    assert!(state.offer.is_none());
    drop(state);
    // Stale requests are dropped without an offer.
    fs::write(
        dir.join("1-1.json"),
        serde_json::to_vec(&SpoolRequest {
            protocol: 1,
            created_ms: 1,
            paths: vec![a.clone()],
        })
        .unwrap(),
    )
    .unwrap();
    poll_spool(&shared, &dir);
    assert_eq!(lock(&shared).outbox.signals.len(), 3);
    drop(fs::remove_dir_all(&dir));
    drop(fs::remove_dir_all(&files));
}

#[test]
fn an_offer_of_130_items_sends_parts_in_the_contract_shape() {
    let (_session, _ws, _client, shared, dir) = native_test_session();
    let items = (1..=130)
        .map(|id| OfferedFile {
            id,
            path: PathBuf::new(),
            name: format!("f{id}.txt"),
            size: id as u64,
            mime: "text/plain".into(),
            mtime_ms: 0,
            sha256: digest(format!("f{id}").as_bytes()),
        })
        .collect();
    publish_offer(&shared, "clipboard", items);
    let messages: Vec<serde_json::Value> = lock(&shared)
        .outbox
        .signals
        .iter()
        .map(|text| serde_json::from_str(text).unwrap())
        .collect();
    assert_eq!(messages.len(), 3);
    let contract: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../fixtures/file-transfer-contract.json"
    ))
    .unwrap();
    let offer_shape: serde_json::Value = serde_json::from_str(
        contract["signaling"]["fileOffer"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let more_shape: serde_json::Value = serde_json::from_str(
        contract["signaling"]["fileOfferMore"]["cases"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let keys = |value: &serde_json::Value| {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(keys(&messages[0]), keys(&offer_shape));
    assert_eq!(keys(&messages[1]), keys(&more_shape));
    assert_eq!(keys(&messages[2]), keys(&more_shape));
    assert_eq!(
        keys(&messages[0]["items"][0]),
        keys(&offer_shape["items"][0])
    );
    for message in &messages[1..] {
        assert_eq!(keys(&message["items"][0]), keys(&more_shape["items"][0]));
    }
    let offer_id = messages[0]["offerId"].as_str().unwrap();
    for message in &messages {
        assert_eq!(message["protocol"], 3);
        assert_eq!(message["offerId"], offer_id);
    }
    assert_eq!(messages[0]["source"], "clipboard");
    let parts: Vec<_> = messages
        .iter()
        .map(|message| {
            let items = message["items"].as_array().unwrap();
            (
                message["type"].as_str().unwrap(),
                message["from"].as_u64(),
                items.len(),
                items[0]["id"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        parts,
        [
            ("file-offer", None, 64, 1),
            ("file-offer-more", Some(64), 64, 65),
            ("file-offer-more", Some(128), 2, 129),
        ]
    );
    fs::remove_dir_all(dir).unwrap();
}
