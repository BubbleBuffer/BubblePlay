use super::*;

#[test]
fn host_sockets_refuse_cleartext_except_to_a_loopback_relay() {
    for kind in [HostSocket::Media, HostSocket::File] {
        for url in [
            "ws://192.168.1.20:8787/host-ws",
            "http://worker.example/host-ws",
        ] {
            let error = socket_request(url, EPOCH, kind, &keyed_route())
                .unwrap_err()
                .to_string();
            assert!(error.contains("loopback"), "{error}");
            assert!(!error.contains(TICKET), "{error}");
        }
    }
    let request = media_request("http://127.0.0.1:8787/host-ws", EPOCH, &keyed_route()).unwrap();
    assert_eq!(
        request.uri().to_string(),
        format!("ws://127.0.0.1:8787/host-media-ws?epoch={EPOCH}&pc={PC}")
    );
}

#[test]
fn rejects_non_canonical_epochs() {
    assert!(valid_epoch(EPOCH));
    assert!(!valid_epoch("0123456789ABCDEF0123456789abcdef"));
    assert!(!valid_epoch("0123"));
}
