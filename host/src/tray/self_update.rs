//! Self-update of an installed BubblePlay: check GitHub for a newer signed release, download it in the
//! background, offer it, and start the installer on one click.
//!
//! Trust (see `bp_update`): the manifest is verified against compiled-in ed25519 keys, the version must be
//! strictly newer, addresses stay on GitHub over HTTPS, and the installer is verified (size, SHA-256) on a file
//! handle that is held open without write or delete sharing from the check until the installer process has
//! started, so the verified bytes are the executed bytes. The installer is started as the normal user; its
//! own setup asks for administrator rights with the usual UAC prompt. Nothing here runs elevated.
//!
//! Files in `%LOCALAPPDATA%\BubblePlay\update`: `config.json` (the check setting, written by this tray only),
//! `state.json` (what the app and the menu show), `manifest.json` (the signed envelope of the downloaded update)
//! and the downloaded installer. The app asks for a step through the pipe of `update_pipe` only; no file starts
//! an install.

use std::fs::{self, File};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bp_update::TrustedKey;
use serde::{Deserialize, Serialize};

#[path = "update_build.rs"]
mod update_build;
#[path = "update_fetch.rs"]
mod update_fetch;
#[path = "update_keys.rs"]
mod update_keys;
#[path = "update_menu.rs"]
mod update_menu;
#[path = "update_pipe.rs"]
mod update_pipe;
#[cfg(feature = "update-test")]
#[path = "update_test.rs"]
mod update_test;

use update_build::{keys_for, running_version, INSTALLER_ARGS};
use update_fetch::{check_and_download, load_ready};
pub use update_menu::{decorate, UpdateMenu};
use update_pipe::PipeCommand;

pub const CMD_UPDATE_APPLY: usize = 17;
pub const CMD_UPDATE_AUTO: usize = 18;
pub const CMD_UPDATE_CHECK: usize = 19;
/// Held by the Flutter app for as long as this PC is a viewer in a session; the installer waits for it to go.
pub const APP_SESSION_MUTEX: &str = "Local\\BubblePlay.App.ViewerSession";

const FIRST_CHECK_DELAY: Duration = Duration::from_secs(90);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(60 * 60);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Look for updates at start and about daily. Missing means on.
    pub auto_check: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { auto_check: true }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    Unavailable,
    Idle,
    Checking,
    Ready(String),
    /// An update is ready but a session is active.
    Blocked(String),
    Error(String),
}

impl Status {
    fn name(&self) -> &'static str {
        match self {
            Status::Unavailable => "unavailable",
            Status::Idle => "idle",
            Status::Checking => "checking",
            Status::Ready(_) => "ready",
            Status::Blocked(_) => "blocked",
            Status::Error(_) => "error",
        }
    }

    fn available(&self) -> Option<&str> {
        match self {
            Status::Ready(version) | Status::Blocked(version) => Some(version),
            _ => None,
        }
    }
}

/// What the app reads from `state.json`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicState<'a> {
    status: &'a str,
    current: String,
    available: Option<&'a str>,
    auto_check: bool,
    last_check_ms: Option<u64>,
    error: Option<&'a str>,
}

pub(super) enum Outcome {
    UpToDate,
    Ready(String),
}

fn spawn_installer(path: &Path) -> std::io::Result<Child> {
    Command::new(path)
        .args(INSTALLER_ARGS)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
}

pub struct Updater {
    dir: PathBuf,
    enabled: bool,
    config: Config,
    status: Status,
    next_check: Option<Instant>,
    last_check_ms: Option<u64>,
    worker: Option<Receiver<Result<Outcome, String>>>,
    /// The installer this tray started and its verified file, kept open (no write or delete sharing) while the
    /// installer process runs. When the process ends (the prompt was declined, setup refused or failed) the handle is
    /// released and the update is offered again; the next launch verifies the file again.
    held: Option<(Child, File)>,
    /// Starts the installer; replaced in tests.
    spawn: fn(&Path) -> std::io::Result<Child>,
    published: String,
    keys: Vec<TrustedKey>,
    commands: Option<Receiver<PipeCommand>>,
    session_mutex: update_pipe::SessionMutex,
}

impl Updater {
    /// `enabled` is false in test mode and when this build has no version or no trusted key.
    pub fn new(data: &Path, enabled: bool) -> Self {
        let mut updater = Self::with_keys(data, enabled, keys_for(data));
        if updater.enabled {
            updater.commands = update_pipe::start();
        }
        updater
    }

    fn with_keys(data: &Path, enabled: bool, keys: Vec<TrustedKey>) -> Self {
        let enabled = enabled && running_version().is_some() && !keys.is_empty();
        let mut updater = Self {
            dir: data.join("update"),
            enabled,
            config: Config::default(),
            status: if enabled {
                Status::Idle
            } else {
                Status::Unavailable
            },
            next_check: None,
            last_check_ms: None,
            worker: None,
            held: None,
            spawn: spawn_installer,
            published: String::new(),
            keys,
            commands: None,
            session_mutex: update_pipe::SessionMutex::default(),
        };
        if enabled {
            updater.load_config();
            updater.restore_ready();
            if updater.config.auto_check {
                updater.next_check = Some(Instant::now() + FIRST_CHECK_DELAY);
            }
            updater.publish();
        }
        updater
    }

    pub fn menu(&self) -> UpdateMenu {
        UpdateMenu {
            enabled: self.enabled,
            ready: self.status.available().map(str::to_owned),
            busy: self.worker.is_some(),
            auto_check: self.config.auto_check,
        }
    }

    /// Called from the tray timer. `session_active` is true while this PC hosts or views a session.
    pub fn tick(&mut self, session_active: bool) {
        if !self.enabled {
            return;
        }
        self.session_mutex.sync(session_active);
        self.collect_result();
        self.reap_installer();
        while let Some(command) = self.commands.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match command {
                PipeCommand::Apply => self.apply(session_active),
                PipeCommand::Check => self.next_check = Some(Instant::now()),
                PipeCommand::AutoCheck(on) => self.set_auto_check(on),
            }
        }
        // Nothing is on offer, so no download belongs here. A restart after an update finds the old installer still
        // held by the setup that started it; it goes once that has ended.
        if self.status == Status::Idle
            && self.worker.is_none()
            && self.held.is_none()
            && update_fetch::has_downloads(&self.dir)
        {
            update_fetch::discard(&self.dir);
        }
        if let Status::Blocked(version) = &self.status {
            if !session_active {
                self.status = Status::Ready(version.clone());
            }
        }
        if self.worker.is_none() && self.next_check.is_some_and(|due| Instant::now() >= due) {
            self.start_check();
        }
        self.publish();
    }

    /// A tray menu command from this module's ids.
    pub fn command(&mut self, id: usize, session_active: bool) {
        if !self.enabled {
            return;
        }
        match id {
            CMD_UPDATE_APPLY => self.apply(session_active),
            CMD_UPDATE_AUTO => self.set_auto_check(!self.config.auto_check),
            CMD_UPDATE_CHECK => self.next_check = Some(Instant::now()),
            _ => {}
        }
        self.publish();
    }

    fn load_config(&mut self) {
        let text = fs::read_to_string(self.dir.join("config.json")).unwrap_or_default();
        if let Ok(config) = serde_json::from_str::<Config>(&text) {
            self.config = config;
        }
    }

    fn set_auto_check(&mut self, on: bool) {
        self.config.auto_check = on;
        self.save_config();
        self.next_check = on.then(|| Instant::now() + Duration::from_secs(5));
    }

    fn save_config(&self) {
        let written = fs::create_dir_all(&self.dir).and_then(|()| {
            let text = serde_json::to_string_pretty(&self.config).unwrap_or_default();
            fs::write(self.dir.join("config.json"), text)
        });
        if let Err(error) = written {
            tracing::warn!("update settings were not saved: {error}");
        }
    }

    fn start_check(&mut self) {
        let Some(running) = running_version() else {
            return;
        };
        self.status = Status::Checking;
        self.next_check = None;
        let (tx, rx) = channel();
        self.worker = Some(rx);
        let dir = self.dir.clone();
        let keys = self.keys.clone();
        std::thread::spawn(move || {
            tx.send(check_and_download(&dir, &running, &keys)).ok();
        });
    }

    fn collect_result(&mut self) {
        let Some(rx) = &self.worker else {
            return;
        };
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("the update check stopped unexpectedly".to_owned())
            }
            Ok(result) => result,
        };
        self.worker = None;
        self.last_check_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_millis() as u64);
        let interval = if result.is_ok() {
            CHECK_INTERVAL
        } else {
            RETRY_INTERVAL
        };
        self.next_check = self.config.auto_check.then(|| Instant::now() + interval);
        match result {
            Ok(Outcome::UpToDate) => self.status = Status::Idle,
            Ok(Outcome::Ready(version)) => self.status = Status::Ready(version),
            Err(message) => {
                tracing::warn!("update check failed: {message}");
                self.status = Status::Error(message);
            }
        }
    }

    /// After a restart: an update downloaded earlier is offered again without another download.
    fn restore_ready(&mut self) {
        if let Some(running) = running_version() {
            if let Ok((manifest, _, _)) = load_ready(&self.dir, &running, &self.keys) {
                self.status = Status::Ready(manifest.version.as_str().to_owned());
            }
        }
    }

    fn apply(&mut self, session_active: bool) {
        let (Status::Ready(version) | Status::Blocked(version)) = self.status.clone() else {
            return;
        };
        self.reap_installer();
        if self.held.is_some() {
            return; // the installer started by this tray is still running
        }
        if session_active {
            self.status = Status::Blocked(version);
            return;
        }
        match self.launch_installer() {
            Ok(()) => tracing::info!("update installer started for {version}"),
            Err(message) => {
                tracing::warn!("update not started: {message}");
                self.status = Status::Error(message);
            }
        }
    }

    /// Verify the signed manifest again, verify the installer on a held handle, then start it.
    fn launch_installer(&mut self) -> Result<(), String> {
        let running = running_version().ok_or("this build has no version")?;
        let (_, path, file) = load_ready(&self.dir, &running, &self.keys)?;
        let child =
            (self.spawn)(&path).map_err(|e| format!("the update installer did not start: {e}"))?;
        self.held = Some((child, file));
        Ok(())
    }

    /// Lets go of the installer's file once its process has ended while this tray lives on.
    fn reap_installer(&mut self) {
        let ended = match self.held.as_mut() {
            Some((child, _)) => !matches!(child.try_wait(), Ok(None)),
            None => false,
        };
        if ended {
            self.held = None;
        }
    }

    fn publish(&mut self) {
        let state = PublicState {
            status: self.status.name(),
            current: running_version()
                .map(|v| v.as_str().to_owned())
                .unwrap_or_default(),
            available: self.status.available(),
            auto_check: self.config.auto_check,
            last_check_ms: self.last_check_ms,
            error: match &self.status {
                Status::Error(message) => Some(message),
                _ => None,
            },
        };
        let Ok(text) = serde_json::to_string(&state) else {
            return;
        };
        if text == self.published {
            return;
        }
        let written = fs::create_dir_all(&self.dir)
            .and_then(|()| fs::write(self.dir.join("state.json"), &text));
        match written {
            Ok(()) => self.published = text,
            Err(error) => tracing::warn!("update state was not written: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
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
    fn long_running(_: &Path) -> std::io::Result<Child> {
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
}
