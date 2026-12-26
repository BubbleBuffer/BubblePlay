//! A host built with `test-input-sink` and `BUBBLEPLAY_TEST_INPUT_FILE` set can run beside an installed BubblePlay
//! that a person is using: it leaves their clipboard and cursor alone and has pipe names of its own. One test per
//! guarantee; each fails when the guard it checks is removed. Without the feature this file is empty (cargo test
//! --features test-input-sink --test test_isolation runs it; the Checks workflow does).
#![cfg(feature = "test-input-sink")]

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc, OnceLock};
use std::time::Duration;

use bubbleplay_host::devices_pipe::{
    current_user_sid, pipe_name_for_sid, DevicesPipe, DevicesPipeConfig, PIPE_NAME_PREFIX,
};
use windows::Win32::Foundation::POINT;
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

const SUFFIX: &str = "isolation_test";

/// Turns the sink on for this test process (once) and returns the recorder file.
fn sink() -> &'static PathBuf {
    static FILE: OnceLock<PathBuf> = OnceLock::new();
    FILE.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("bp-isolation-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::env::set_var("BUBBLEPLAY_TEST_INPUT_FILE", &path);
        std::env::set_var("BUBBLEPLAY_TEST_PIPE_SUFFIX", SUFFIX);
        path
    })
}

fn cursor() -> POINT {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.expect("GetCursorPos");
    point
}

#[test]
fn the_real_clipboard_is_left_alone() {
    sink();
    let before = unsafe { GetClipboardSequenceNumber() };
    assert!(bubbleplay_host::clipboard::set_text("a test host must not write this").is_err());
    assert!(
        bubbleplay_host::clipboard::set_files(&[PathBuf::from(r"C:\Windows\notepad.exe")]).is_err()
    );
    assert!(bubbleplay_host::clipboard::read_text().is_err());
    assert_eq!(
        unsafe { GetClipboardSequenceNumber() },
        before,
        "the clipboard changed"
    );
}

#[test]
fn the_cursor_is_not_moved() {
    let file = sink();
    let before = cursor();
    let target = POINT {
        x: if before.x > 100 {
            before.x - 37
        } else {
            before.x + 37
        },
        y: if before.y > 100 {
            before.y - 23
        } else {
            before.y + 23
        },
    };
    // Control: this machine lets a program move the cursor, so an unmoved cursor below means something.
    unsafe { SetCursorPos(target.x, target.y) }.expect("SetCursorPos");
    let movable = cursor().x == target.x && cursor().y == target.y;
    unsafe { SetCursorPos(before.x, before.y) }.expect("SetCursorPos back");
    if !movable {
        eprintln!("INCONCLUSIVE: this machine did not let the test move the cursor");
        return;
    }
    assert!(bubbleplay_host::follow_window::set_cursor(
        target.x, target.y
    ));
    let after = cursor();
    assert_eq!((after.x, after.y), (before.x, before.y), "the cursor moved");
    let record = std::fs::read_to_string(file).unwrap_or_default();
    assert!(
        record.contains(&format!(
            "\"kind\":\"cursor\",\"x\":{},\"y\":{}",
            target.x, target.y
        )),
        "the move was not recorded: {record}"
    );
}

#[test]
fn two_hosts_side_by_side_have_pipes_of_their_own() {
    sink();
    let sid = current_user_sid().expect("sid");
    let installed = format!("{PIPE_NAME_PREFIX}{sid}");
    let ours = pipe_name_for_sid(&sid);
    assert_ne!(ours, installed);
    assert!(ours.ends_with(&format!("-{SUFFIX}")), "{ours}");
    let start = |name: String| {
        let config = DevicesPipeConfig {
            pipe_name: name,
            sid: sid.clone(),
            client: None,
            pc_name: "TEST".into(),
            pc_id: "77VH-7M56-8GJK-Y12J".into(),
            relay_origin: "https://play.example.com".into(),
            relay_online: Arc::new(AtomicBool::new(false)),
            relay_poll: Duration::from_millis(50),
        };
        DevicesPipe::start(config, mpsc::channel().0)
    };
    // The installed host holds the production name (first instance); the test host still starts.
    let _installed = start(installed).expect("the stand-in for the installed host starts");
    let _ours = start(ours.clone()).expect("the test host starts beside it");
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&ours)
        .expect("the test host's pipe accepts a client");
}
