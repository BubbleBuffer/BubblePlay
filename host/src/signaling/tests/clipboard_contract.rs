use super::*;

#[test]
fn input_capabilities_and_clipboard_messages_match_the_contract() {
    let contract: serde_json::Value =
        serde_json::from_str(include_str!("../../../../fixtures/input-contract.json")).unwrap();
    let encoded = serde_json::to_value(super::super::input_capabilities_message()).unwrap();
    assert_eq!(encoded["type"], "input-capabilities");
    assert_eq!(encoded["protocol"], 1);
    for key in contract["inputCapabilities"]["flags"].as_array().unwrap() {
        assert_eq!(encoded[key.as_str().unwrap()], true, "{key}");
    }
    assert_eq!(
        encoded["clipboardMaxBytes"],
        contract["clipboardPacket"]["maxBytes"]
    );
    let chunk = serde_json::to_value(SignalMsg::Clipboard {
        protocol: 1,
        id: 3,
        index: 0,
        count: 1,
        text: "hé".into(),
    })
    .unwrap();
    assert_eq!(
        chunk,
        serde_json::json!({"type":"clipboard","protocol":1,"id":3,"index":0,"count":1,"text":"hé"})
    );
    assert_eq!(
        contract["hostClipboardMessage"]["type"],
        serde_json::json!("clipboard")
    );
    // The copy notice carries nothing but its type and protocol.
    assert_eq!(
        serde_json::to_value(SignalMsg::ClipboardCopied { protocol: 1 }).unwrap(),
        contract["hostClipboardCopiedMessage"]
    );
}
