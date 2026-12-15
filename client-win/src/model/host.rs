use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostRun {
    Starting,
    #[default]
    Running,
    Restarting {
        in_secs: u32,
    },
    Stopped,
    NotConfigured,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConnectedViewer {
    pub name: String,
    /// Display text, e.g. "09:12".
    pub since: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostSettings {
    pub stream_sound: bool,
    pub admin_mode: bool,
    pub start_at_login: bool,
    /// Takes effect after a host restart.
    pub cpu_mode: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostSetting {
    StreamSound(bool),
    AdminMode(bool),
    StartAtLogin(bool),
    CpuMode(bool),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BuildInfo {
    pub hash: String,
    pub state: BuildState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildState {
    NoRecord,
    Pending,
    Probation,
    #[default]
    Good,
    RolledBack,
    Failed,
}
