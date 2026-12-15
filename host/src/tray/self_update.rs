//! Self-update of an installed BubblePlay: check GitHub for a newer signed release, download it in the
//! background, offer it, and start the installer on one click.
//!
//! Trust (see `bp_update`): the manifest is verified against compiled-in ed25519 keys, the version must be
//! strictly newer, addresses stay on GitHub over HTTPS, and the installer is verified (size, SHA-256) on a file
//! handle that is held open without write or delete sharing from the check until the installer process has
//! started, so the verified bytes are the executed bytes. The installer is started as the normal user; its
//! own setup asks for administrator rights with the usual UAC prompt. Nothing here runs elevated.
//!
//! Files in `%LOCALAPPDATA%\BubblePlay\update`: `config.json` (the check setting), `state.json` (what the app and
//! the menu show), `request.json` (the app asks for "apply" or "check"), `manifest.json` (the signed envelope of
//! the downloaded update) and the downloaded installer.

use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bp_update::{verify_installer, TrustedKey, Version};
use serde::{Deserialize, Serialize};

#[path = "update_fetch.rs"]
mod update_fetch;
#[path = "update_menu.rs"]
mod update_menu;

use update_fetch::{check_and_download, load_ready};
pub use update_menu::{decorate, UpdateMenu};

pub const CMD_UPDATE_APPLY: usize = 17;
pub const CMD_UPDATE_AUTO: usize = 18;
pub const CMD_UPDATE_CHECK: usize = 19;
/// Held by the Flutter app for as long as this PC is a viewer in a session; the installer waits for it to go.
pub const APP_SESSION_MUTEX: &str = "Local\\BubblePlay.App.ViewerSession";

/// Public keys this build trusts for update manifests: the current key and, while a rotation is under way, the
/// next one. Empty until the project's release key exists: with no key nothing verifies and updating stays off.
pub const TRUSTED_KEYS: &[TrustedKey] = &[];

const FIRST_CHECK_DELAY: Duration = Duration::from_secs(90);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(60 * 60);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FILE_SHARE_READ: u32 = 1;

/// The version this build is, from the repository's VERSION file (build.rs).
fn running_version() -> Option<Version> {
    Version::parse(option_env!("BUBBLEPLAY_VERSION")?).ok()
}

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

#[derive(Deserialize)]
struct Request {
    action: String,
}

pub(super) enum Outcome {
    UpToDate,
    Ready(String),
}

pub struct Updater {
    dir: PathBuf,
    enabled: bool,
    config: Config,
    status: Status,
    next_check: Option<Instant>,
    last_check_ms: Option<u64>,
    worker: Option<Receiver<Result<Outcome, String>>>,
    /// The verified installer, kept open (no write or delete sharing) until this tray exits.
    #[allow(dead_code)] // only held: the open handle is the protection
    held: Option<File>,
    published: String,
}

impl Updater {
    /// `enabled` is false in test mode and when this build has no version or no trusted key.
    pub fn new(data: &Path, enabled: bool) -> Self {
        let enabled = enabled && running_version().is_some() && !TRUSTED_KEYS.is_empty();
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
            published: String::new(),
        };
        if enabled {
            updater.reload_config();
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
        self.reload_config();
        self.collect_result();
        if let Some(request) = self.take_request() {
            match request.as_str() {
                "apply" => self.apply(session_active),
                "check" => self.next_check = Some(Instant::now()),
                _ => {}
            }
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
        match id {
            CMD_UPDATE_APPLY => self.apply(session_active),
            CMD_UPDATE_AUTO => {
                self.config.auto_check = !self.config.auto_check;
                self.save_config();
                self.next_check = self
                    .config
                    .auto_check
                    .then(|| Instant::now() + Duration::from_secs(5));
            }
            CMD_UPDATE_CHECK => self.next_check = Some(Instant::now()),
            _ => {}
        }
        self.publish();
    }

    fn reload_config(&mut self) {
        let Ok(text) = fs::read_to_string(self.dir.join("config.json")) else {
            return;
        };
        let Ok(config) = serde_json::from_str::<Config>(&text) else {
            return;
        };
        if config.auto_check && !self.config.auto_check && self.next_check.is_none() {
            self.next_check = Some(Instant::now() + Duration::from_secs(5));
        }
        if !config.auto_check {
            self.next_check = None;
        }
        self.config = config;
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

    fn take_request(&self) -> Option<String> {
        let path = self.dir.join("request.json");
        let text = fs::read_to_string(&path).ok()?;
        fs::remove_file(&path).ok()?;
        serde_json::from_str::<Request>(&text)
            .ok()
            .map(|r| r.action)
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
        std::thread::spawn(move || {
            tx.send(check_and_download(&dir, &running, TRUSTED_KEYS))
                .ok();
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
            if let Ok((manifest, _)) = load_ready(&self.dir, &running, TRUSTED_KEYS) {
                self.status = Status::Ready(manifest.version.as_str().to_owned());
            }
        }
    }

    fn apply(&mut self, session_active: bool) {
        let (Status::Ready(version) | Status::Blocked(version)) = self.status.clone() else {
            return;
        };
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
        let (manifest, path) = load_ready(&self.dir, &running, TRUSTED_KEYS)?;
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .map_err(|e| format!("the update installer cannot be opened: {e}"))?;
        verify_installer(&mut file, &manifest).map_err(|e| e.to_string())?;
        Command::new(&path)
            .args(["/SILENT", "/NORESTART"])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("the update installer did not start: {e}"))?;
        self.held = Some(file);
        Ok(())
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
