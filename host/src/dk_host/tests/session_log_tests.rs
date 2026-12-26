use super::*;
use crate::admin_agent::client::{VIEWER_ENDED_MARKER, VIEWER_STARTED_MARKER};
use tracing_subscriber::layer::SubscriberExt;

/// The start and end line of one session, as the host's log file has them after redaction.
#[test]
fn the_host_log_names_the_kind_of_viewer_at_the_start_and_end_of_a_session() {
    let epoch = fixture()["handshake"]["sessionEpoch"].clone();
    for (client, want, transport) in [
        (Some(json!("web")), "web", "webrtc"),
        (Some(json!("windows")), "windows", "wss"),
        (Some(json!("android-flutter")), "android-flutter", "wss"),
        (Some(json!("android-native")), "android-native", "wss"),
        (Some(json!("Web 1.0 on Someone's PC")), "unknown", "wss"),
        (None, "unknown", "wss"),
        (Some(json!(["web"])), "unknown", "none"),
    ] {
        let scratch = Scratch::new();
        let dir = scratch.0.join("host-log");
        std::fs::create_dir(&dir).unwrap();
        let logger =
            crate::logging::Logger::new(crate::logging::LogConfig::new("host", dir.clone()));
        let (mut host, _ui) = controller(&scratch.list(), true);
        let mut caps = json!({"type":"caps","caps":["control-aead-v1"]});
        if let Some(client) = &client {
            caps["client"] = client.clone();
        }
        let subscriber = tracing_subscriber::registry().with(logger.layer());
        {
            let _serial = crate::test_tracing::serial();
            tracing::subscriber::with_default(subscriber, || {
                handshake(&mut host);
                let mut viewer = viewer_sealer();
                host.receive(&ctl_json(&mut viewer, caps)).unwrap();
                match transport {
                    "webrtc" => webrtc_offer_and_binds(&mut host, &mut viewer),
                    "wss" => {
                        host.receive(&ctl_json(&mut viewer, wss_start(&epoch, 4)))
                            .unwrap();
                    }
                    _ => {}
                }
                host.peer_left();
            });
        }
        logger.shutdown();
        let lines: Vec<Value> = std::fs::read_dir(&dir)
            .unwrap()
            .flat_map(|file| {
                let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
                text.lines()
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect::<Vec<Value>>()
            })
            .filter(|line| string(&line["msg"]).starts_with("device session "))
            .collect();
        assert_eq!(lines.len(), 2, "{client:?}: {lines:?}");
        // The tray takes any line with one of its markers for a viewer coming or going.
        for marker in [VIEWER_STARTED_MARKER, VIEWER_ENDED_MARKER] {
            assert!(lines.iter().all(|line| !line.to_string().contains(marker)));
        }
        assert_eq!(lines[0]["msg"], "device session started");
        assert_eq!(lines[0]["fields"], json!({"client": want}), "{client:?}");
        assert_eq!(lines[1]["msg"], "device session ended");
        let ended = &lines[1]["fields"];
        assert_eq!(ended["client"], want, "{client:?}");
        assert_eq!(ended["transport"], transport, "{client:?}");
        assert!(ended["duration_s"].is_u64(), "{ended}");
        assert!(lines.iter().all(|line| line["session"] == epoch));
    }
}
