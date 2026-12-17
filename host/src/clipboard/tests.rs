use super::*;

#[test]
fn watcher_retries_busy_reads_but_consumes_unsupported_formats() {
    let mut watcher = ClipboardWatcher::default();
    assert!(!watcher.observe(5, true));
    assert!(watcher.observe(6, false));
    assert_eq!(
        watcher.finish_read(Some(5), Err(anyhow::anyhow!("busy"))),
        None
    );
    assert!(watcher.observe(6, false), "busy copy gets another attempt");
    assert_eq!(watcher.finish_read(Some(5), Ok(None)), None);
    assert!(
        !watcher.observe(6, false),
        "unsupported image does not spin"
    );
}

#[test]
fn chunks_respect_byte_limit_and_code_points() {
    let text = "aé€😀".repeat(1000);
    let chunks = chunk_text(&text, 7);
    assert!(chunks
        .iter()
        .all(|chunk| chunk.len() <= 7 && !chunk.is_empty()));
    assert_eq!(chunks.concat(), text);
    assert_eq!(chunk_text("", 32), vec![""]);
    assert_eq!(chunk_text("abc", 32), vec!["abc"]);
    let full = "x".repeat(MAX_CLIPBOARD_BYTES);
    assert_eq!(chunk_text(&full, HOST_CHUNK_BYTES).len(), 32);
}

#[test]
fn newlines_are_normalized_without_doubling_crlf() {
    assert_eq!(
        normalize_newlines_for_windows("a\nb\r\nc\n"),
        "a\r\nb\r\nc\r\n"
    );
    assert_eq!(normalize_newlines_for_windows("plain"), "plain");
}

#[test]
fn hdrop_payload_is_a_wide_double_nul_list() {
    let bytes = hdrop_bytes(&[
        std::path::PathBuf::from(r"C:\a.txt"),
        std::path::PathBuf::from("b"),
    ]);
    assert_eq!(&bytes[0..4], &20u32.to_le_bytes());
    assert_eq!(&bytes[16..20], &1i32.to_le_bytes());
    let units: Vec<u16> = bytes[20..]
        .chunks(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let expected: Vec<u16> = "C:\\a.txt\0b\0\0".encode_utf16().collect();
    assert_eq!(units, expected);
}

#[test]
fn watcher_reports_only_foreign_changes_after_a_baseline() {
    let mut watcher = ClipboardWatcher::default();
    assert!(
        !watcher.observe(5, false),
        "first observation is a baseline"
    );
    assert!(!watcher.observe(5, false));
    assert!(watcher.observe(6, false));
    watcher.note_own_change(9);
    assert!(!watcher.observe(9, false), "own writes are not echoed");
    assert!(!watcher.observe(10, true), "reset re-baselines");
    assert!(!watcher.observe(0, false), "no clipboard access");
}
