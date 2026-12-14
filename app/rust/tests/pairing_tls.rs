//! Pairing over `wss://` with the app core's feature set (`bubbleplay-client` without the egui
//! client, which is where rustls got its `ring` provider from in the egui build). A relay
//! address with TLS must reach the handshake, not die building the TLS client config.

use std::net::TcpListener;
use std::time::{Duration, Instant};

use bubbleplay_app_core::backend::{AppBackend, Paths};
use bubbleplay_client::model::{Action, Backend, Flow};

#[test]
fn pairing_to_an_https_relay_fails_with_a_relay_error_not_a_dead_thread() {
    let dir = std::env::temp_dir().join(format!("bp-app-core-pair-tls-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // A relay that takes the TCP connection and hangs up: TLS fails after the config is built.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(4) {
            drop(stream);
        }
    });

    let mut backend = AppBackend::new(Paths::in_dir(&dir));
    backend.act(Action::CreateKey);
    backend.act(Action::CancelFlow);
    backend.act(Action::SubmitPairing {
        link: Some(format!(
            "bubbleplay://pair?relay=https%3A%2F%2F127.0.0.1%3A{port}&pc=77VH-7M56-8GJK-Y12J&code=70Q1K-9MXR1"
        )),
        pc_id: String::new(),
        code: String::new(),
        relay: String::new(),
    });

    let deadline = Instant::now() + Duration::from_secs(30);
    let error = loop {
        if let Some(Flow::PairEnter {
            error: Some(error), ..
        }) = backend.snapshot().flow
        {
            break error;
        }
        assert!(
            Instant::now() < deadline,
            "the pairing never returned to the form"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        error.contains("could not be reached"),
        "expected a relay error, got: {error}"
    );
}
