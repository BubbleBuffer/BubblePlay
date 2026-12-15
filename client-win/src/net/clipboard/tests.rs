use super::*;
use serde_json::json;

fn text(id: u64, index: u64, count: u64, text: &str) -> Value {
    json!({"type": "clipboard", "protocol": 1, "id": id, "index": index, "count": count, "text": text})
}

fn image(id: u64, index: u64, count: u64, text: &str) -> Value {
    json!({"type": "clipboard-image", "protocol": 1, "id": id, "index": index,
        "count": count, "text": text, "mimeType": "image/png"})
}

fn png(width: u32, height: u32) -> String {
    let mut data = PNG_SIGNATURE.to_vec();
    data.extend_from_slice(&13u32.to_be_bytes());
    data.extend_from_slice(b"IHDR");
    data.extend_from_slice(&width.to_be_bytes());
    data.extend_from_slice(&height.to_be_bytes());
    data.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    base64::engine::general_purpose::STANDARD.encode(data)
}

#[test]
fn chunks_are_reassembled_under_the_web_viewers_rules() {
    let mut receiver = Reassembly::default();
    // In order, split text arrives whole.
    assert_eq!(receiver.push(&text(1, 0, 2, "ab")), None);
    assert_eq!(
        receiver.push(&text(1, 1, 2, "cd")),
        Some(Content::Text("abcd".into()))
    );
    // A gap, another id, a changed count or a different kind resets, and the rest is lost.
    for second in [
        text(1, 2, 3, "x"),
        text(2, 1, 2, "x"),
        text(1, 1, 3, "x"),
        image(1, 1, 2, "AAAA"),
    ] {
        assert_eq!(receiver.push(&text(1, 0, 2, "ab")), None);
        assert_eq!(receiver.push(&second), None);
        assert_eq!(receiver.push(&text(1, 1, 2, "cd")), None, "{second}");
    }
    // Fields the web viewer refuses.
    let mut with_mime = text(1, 0, 1, "a");
    with_mime["mimeType"] = json!("text/plain");
    let mut bad_protocol = text(1, 0, 1, "a");
    bad_protocol["protocol"] = json!(2);
    for bad in [
        with_mime,
        bad_protocol,
        text(1, 0, 65, "a"),
        text(1, 0, 0, "a"),
        text(1, 2, 2, "a"),
        text(u64::from(u32::MAX) + 1, 0, 1, "a"),
        text(1, 0, 1, &"a".repeat(CHUNK_BYTES + 1)),
        json!({"type": "clipboard", "protocol": 1, "id": 1, "index": 0, "count": 1}),
    ] {
        assert_eq!(receiver.push(&bad), None, "{bad}");
    }
    assert_eq!(
        receiver.push(&text(1, 0, 1, "ok")),
        Some(Content::Text("ok".into()))
    );
    // The whole text may not pass 1 MiB: 33 chunks of 32 KiB do.
    let piece = "a".repeat(CHUNK_BYTES);
    let mut last = None;
    for index in 0..33 {
        last = receiver.push(&text(7, index, 33, &piece));
    }
    assert_eq!(last, None);
}

#[test]
fn images_must_be_small_valid_pngs() {
    let mut receiver = Reassembly::default();
    let good = png(4, 3);
    let Some(Content::Png(data)) = receiver.push(&image(1, 0, 1, &good)) else {
        panic!("a valid png is kept");
    };
    assert_eq!(data.len(), 33);
    for bad in [
        png(0, 3),
        png(5000, 5000),
        base64::engine::general_purpose::STANDARD
            .encode(b"not a png at all, not a png at all."),
        "A=A=".to_owned(),
        "AAAA!".to_owned(),
    ] {
        assert_eq!(receiver.push(&image(1, 0, 1, &bad)), None, "{bad}");
    }
}

#[test]
fn nothing_is_kept_without_the_capability_or_on_the_secure_desktop() {
    let clipboard = RemoteClipboard::default();
    clipboard.set_auto_copy(false);
    clipboard.receive(&text(1, 0, 1, "early"));
    assert!(!clipboard.pending());
    clipboard.set_capable(true);
    clipboard.receive(&text(1, 0, 1, "kept"));
    assert!(clipboard.pending());
    clipboard.set_secure(true);
    assert!(!clipboard.pending());
    clipboard.receive(&text(2, 0, 1, "secret"));
    assert!(!clipboard.pending());
    clipboard.set_secure(false);
    clipboard.receive(&text(3, 0, 1, "again"));
    assert!(clipboard.pending());
    clipboard.set_capable(false);
    assert!(!clipboard.pending());
}
