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

use crate::supervisor::HostEvent;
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
#[path = "update_mode.rs"]
mod update_mode;
#[path = "update_pipe.rs"]
mod update_pipe;
#[path = "update_signals.rs"]
mod update_signals;
#[cfg(feature = "update-test")]
#[path = "update_test.rs"]
mod update_test;

use update_build::{keys_for, running_version, INSTALLER_ARGS};
use update_fetch::{check_and_download, load_ready};
pub use update_menu::{decorate, UpdateMenu};
use update_pipe::PipeCommand;
use update_signals::NamedMutex;

pub const CMD_UPDATE_APPLY: usize = 17;
pub const CMD_UPDATE_AUTO: usize = 18;
pub const CMD_UPDATE_CHECK: usize = 19;
/// Held by the Flutter app for as long as this PC is a viewer in a session; setup waits for it to go.
const APP_SESSION_MUTEX: &str = "Local\\BubblePlay.App.ViewerSession";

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
    Error(String),
}

/// The sessions this PC is in right now.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sessions {
    /// Someone views or controls this PC.
    pub hosting: bool,
    /// The app on this PC views another one.
    pub viewing: bool,
}

impl Sessions {
    pub fn now(hosting: bool) -> Self {
        Self {
            hosting,
            viewing: crate::platform::named_mutex_exists(APP_SESSION_MUTEX),
        }
    }

    pub fn any(self) -> bool {
        self.hosting || self.viewing
    }
}

impl Status {
    fn name(&self) -> &'static str {
        match self {
            Status::Unavailable => "unavailable",
            Status::Idle => "idle",
            Status::Checking => "checking",
            Status::Ready(_) => "ready",
            Status::Error(_) => "error",
        }
    }

    fn available(&self) -> Option<&str> {
        match self {
            Status::Ready(version) => Some(version),
            _ => None,
        }
    }
}

/// What the app reads from `state.json`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicState<'a> {
    /// Admin mode is on now, and a request for it is under way (the app's switch).
    admin_mode: bool,
    admin_pending: bool,
    admin_failed: bool,
    /// Why: `release`, `session` or `installer` (see `AdminFailure`).
    admin_failed_reason: Option<&'static str>,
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

/// `admin_mode`: the installer switches to the protected layout (see `update_mode`).
fn spawn_installer(path: &Path, admin_mode: bool) -> std::io::Result<Child> {
    Command::new(path)
        .args(INSTALLER_ARGS)
        .args(admin_mode.then_some("/ADMINMODE"))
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
    spawn: fn(&Path, bool) -> std::io::Result<Child>,
    /// An Admin mode request from a per-user install is running (check, download or installer); see `update_mode`.
    pending_admin: bool,
    /// The last Admin mode request could not be carried out; nothing changed.
    admin_failed: Option<update_mode::AdminFailure>,
    /// Whether a session ran at the last tick (asked again right before an installer starts).
    session_now: bool,
    admin_request: Option<bool>,
    published: String,
    keys: Vec<TrustedKey>,
    commands: Option<Receiver<PipeCommand>>,
    /// The person asked for the update while this PC viewed another one: it starts when that session ends. Only in
    /// memory, so a restart of the tray forgets it.
    start_after_viewing: bool,
    session_mutex: NamedMutex,
    /// The host is registered with the relay.
    online: bool,
    /// Not in test mode: a second tray must not speak for the installed one.
    online_mutex: Option<NamedMutex>,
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
        let online_mutex = enabled.then(|| NamedMutex::new(update_signals::RELAY_ONLINE));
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
            pending_admin: false,
            admin_failed: None,
            session_now: false,
            admin_request: None,
            published: String::new(),
            keys,
            commands: None,
            start_after_viewing: false,
            session_mutex: NamedMutex::new(update_signals::HOST_SESSION),
            online: false,
            online_mutex,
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

    /// What the supervisor saw of the host, for the online mutex.
    pub fn host_event(&mut self, event: HostEvent) {
        match event {
            HostEvent::Registered => self.online = true,
            HostEvent::Started | HostEvent::Unregistered | HostEvent::Exited => self.online = false,
            HostEvent::ViewerStarted | HostEvent::ViewerEnded => {}
        }
    }

    /// Called from the tray timer.
    pub fn tick(&mut self, sessions: Sessions) {
        let online = self.online;
        #[cfg(feature = "update-test")]
        let online = online || update_test::counts_as_online(&self.dir);
        if let Some(mutex) = &mut self.online_mutex {
            mutex.sync(online);
        }
        if !self.enabled {
            return;
        }
        self.session_now = sessions.any();
        self.session_mutex.sync(sessions.any());
        self.collect_result();
        self.reap_installer();
        while let Some(command) = self.commands.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match command {
                PipeCommand::Apply => self.apply(sessions),
                PipeCommand::Check => self.next_check = Some(Instant::now()),
                PipeCommand::AutoCheck(on) => self.set_auto_check(on),
                PipeCommand::AdminMode(on) => self.admin_command(on, sessions.any()),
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
        if self.start_after_viewing && !sessions.viewing && self.worker.is_none() {
            self.start_after_viewing = false;
            self.apply(sessions);
        }
        if self.worker.is_none() && self.next_check.is_some_and(|due| Instant::now() >= due) {
            self.start_check();
        }
        self.publish();
    }

    /// A tray menu command from this module's ids.
    pub fn command(&mut self, id: usize, sessions: Sessions) {
        if !self.enabled {
            return;
        }
        match id {
            CMD_UPDATE_APPLY => self.apply(sessions),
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
        let same_ok = self.pending_admin;
        std::thread::spawn(move || {
            tx.send(check_and_download(&dir, &running, &keys, same_ok))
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
        self.after_admin_check();
    }

    /// After a restart: an update downloaded earlier is offered again without another download.
    fn restore_ready(&mut self) {
        if let Some(running) = running_version() {
            if let Ok((manifest, _, _)) = load_ready(&self.dir, &running, &self.keys, false) {
                self.status = Status::Ready(manifest.version.as_str().to_owned());
            }
        }
    }

    /// The person asked for the update. While this PC is hosting the installer starts at once, so that its prompt can
    /// be approved through the session; setup itself waits for the session to end before it stops anything.
    fn apply(&mut self, sessions: Sessions) {
        let Status::Ready(version) = self.status.clone() else {
            return;
        };
        self.reap_installer();
        if self.held.is_some() {
            return; // the installer started by this tray is still running
        }
        if sessions.viewing {
            self.start_after_viewing = true;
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
        let (_, path, file) = load_ready(&self.dir, &running, &self.keys, self.pending_admin)?;
        let child = (self.spawn)(&path, self.pending_admin)
            .map_err(|e| format!("the update installer did not start: {e}"))?;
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
            self.admin_installer_ended();
        }
    }

    fn publish(&mut self) {
        // While Admin mode is being set up the downloaded installer is not an update on offer.
        let offered = !self.pending_admin;
        let state = PublicState {
            admin_mode: bubbleplay_host::admin_mode::effective_for_console(),
            admin_pending: self.pending_admin,
            admin_failed: self.admin_failed.is_some(),
            admin_failed_reason: self.admin_failed.map(update_mode::AdminFailure::name),
            status: if offered {
                self.status.name()
            } else {
                "checking"
            },
            current: running_version()
                .map(|v| v.as_str().to_owned())
                .unwrap_or_default(),
            available: self.status.available().filter(|_| offered),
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
#[path = "self_update_tests.rs"]
mod tests;
