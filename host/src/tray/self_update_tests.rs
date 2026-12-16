//! Tests of `self_update`; the module body lives in a file of its own to keep that file short.

use super::*;
use bp_update::testing::{signed_manifest, trusted_key};

const INSTALLER: &[u8] = b"synthetic installer, never run";

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bp-update-{name}-{}", std::process::id()));
    fs::remove_dir_all(&dir).ok();
    dir
}

/// A tray whose data folder holds a downloaded, correctly signed update newer than this build.
fn with_download(name: &str) -> (Updater, PathBuf) {
    let data = folder(name);
    let update = data.join("update");
    fs::create_dir_all(&update).expect("test folder");
    fs::write(
        update.join("manifest.json"),
        signed_manifest("t", 7, "9.0.0", INSTALLER),
    )
    .expect("manifest");
    fs::write(update.join("BubblePlay-Setup-9.0.0.exe"), INSTALLER).expect("installer");
    (
        Updater::with_keys(&data, true, vec![trusted_key("t", 7)]),
        data,
    )
}

#[test]
fn a_build_without_keys_never_checks_downloads_or_installs() {
    let data = folder("nokeys");
    let mut updater = Updater::with_keys(&data, true, Vec::new());
    assert!(!updater.menu().enabled);
    assert_eq!(updater.status, Status::Unavailable);
    updater.tick(false);
    updater.command(CMD_UPDATE_CHECK, false);
    updater.command(CMD_UPDATE_APPLY, false);
    assert_eq!(updater.status, Status::Unavailable);
    assert!(updater.worker.is_none() && updater.next_check.is_none());
    assert!(!data.exists(), "nothing is written without keys");
}

#[test]
fn a_ready_update_waits_for_the_click_and_for_the_session_to_end() {
    let (mut updater, data) = with_download("click");
    assert_eq!(updater.status, Status::Ready("9.0.0".to_owned()));
    for _ in 0..3 {
        updater.tick(false);
    }
    assert_eq!(updater.status, Status::Ready("9.0.0".to_owned()));
    assert!(updater.held.is_none(), "no install starts without a click");
    updater.command(CMD_UPDATE_APPLY, true);
    assert_eq!(updater.status, Status::Blocked("9.0.0".to_owned()));
    assert!(updater.held.is_none(), "no install starts during a session");
    updater.tick(false);
    assert_eq!(updater.status, Status::Ready("9.0.0".to_owned()));
    assert!(
        updater.held.is_none(),
        "the end of a session is not a click"
    );
    fs::remove_dir_all(data).ok();
}

/// A stand-in installer that keeps running until the test ends it.
fn long_running(_: &Path, _: bool) -> std::io::Result<Child> {
    Command::new("cmd.exe")
        .args(["/C", "ping -n 60 127.0.0.1 >nul"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
}

#[test]
fn a_declined_or_failed_installer_does_not_block_the_next_click() {
    let (mut updater, data) = with_download("relaunch");
    updater.spawn = long_running;
    updater.command(CMD_UPDATE_APPLY, false);
    assert!(updater.held.is_some(), "the click starts the installer");
    let first = updater.held.as_ref().map(|(child, _)| child.id());
    updater.command(CMD_UPDATE_APPLY, false);
    assert_eq!(
        updater.held.as_ref().map(|(child, _)| child.id()),
        first,
        "a second click while it runs starts nothing"
    );
    // The prompt was declined or setup refused: the installer process ends, this tray lives on.
    if let Some((child, _)) = updater.held.as_mut() {
        child.kill().expect("end the stand-in installer");
        child.wait().expect("reap it");
    }
    updater.tick(false);
    assert!(updater.held.is_none(), "the file is released once it ends");
    assert_eq!(updater.status, Status::Ready("9.0.0".to_owned()));
    updater.command(CMD_UPDATE_APPLY, false);
    let second = updater.held.as_ref().map(|(child, _)| child.id());
    assert!(
        second.is_some() && second != first,
        "the update can be started again"
    );
    if let Some((child, _)) = updater.held.as_mut() {
        child.kill().ok();
        child.wait().ok();
    }
    fs::remove_dir_all(data).ok();
}

#[test]
fn an_admin_mode_request_never_starts_the_installer_while_a_session_is_active() {
    // The release is downloaded and checked, then a session starts before the installer would: the request ends
    // with the reason, nothing is started and the download goes.
    let (mut updater, data) = with_download("admin-session");
    updater.pending_admin = true;
    updater.status = Status::Ready("9.0.0".to_owned());
    updater.session_now = true;
    updater.after_admin_check();
    assert_eq!(
        updater.admin_failed(),
        Some(update_mode::AdminFailure::SessionActive)
    );
    assert!(updater.held.is_none(), "no installer was started");
    assert!(!updater.pending_admin);
    assert!(!update_fetch::has_downloads(&updater.dir));
    fs::remove_dir_all(data).ok();
}

#[test]
fn an_admin_mode_request_without_a_release_changes_nothing_and_says_so() {
    // The check ended with an error (nothing published yet, offline): the request is over, the downloaded
    // files are gone and no installer was started.
    let (mut updater, data) = with_download("admin-failed");
    updater.pending_admin = true;
    updater.status = Status::Error("the update check failed".to_owned());
    updater.after_admin_check();
    assert_eq!(
        updater.admin_failed(),
        Some(update_mode::AdminFailure::NoRelease),
        "the app is told"
    );
    assert!(!updater.pending_admin);
    assert_eq!(updater.status, Status::Idle);
    assert!(updater.held.is_none(), "no installer was started");
    assert!(!update_fetch::has_downloads(&updater.dir));
    fs::remove_dir_all(data).ok();
}
