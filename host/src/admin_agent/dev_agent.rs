//! The tray's isolated test mode may use an unelevated development agent. That setting exists only in test builds
//! (cargo feature `admin-agent-dev`, off by default): a build without the feature does not contain its name and
//! never reads it. `tools/check-release-binaries.ps1` looks for the name in the release package.

#[cfg(feature = "admin-agent-dev")]
mod enabled {
    const SETTING: &str = "BUBBLEPLAY_ADMIN_AGENT_ALLOW_DEV";

    /// The setting is on in this process's environment.
    pub fn requested() -> bool {
        std::env::var_os(SETTING).is_some_and(|v| v == "1")
    }

    /// What the tray hands its host child: on in the isolated test mode, and never inherited otherwise.
    pub fn child_env(test_mode: bool) -> Option<(String, String)> {
        Some((
            SETTING.to_owned(),
            if test_mode { "1" } else { "" }.to_owned(),
        ))
    }

    /// Whether the tray's agent probe may accept a development agent.
    pub fn probe_allowed(test_mode: bool) -> bool {
        test_mode
    }
}

#[cfg(not(feature = "admin-agent-dev"))]
mod disabled {
    pub fn requested() -> bool {
        false
    }

    pub fn child_env(_test_mode: bool) -> Option<(String, String)> {
        None
    }

    pub fn probe_allowed(_test_mode: bool) -> bool {
        false
    }
}

#[cfg(not(feature = "admin-agent-dev"))]
pub use disabled::{child_env, probe_allowed, requested};
#[cfg(feature = "admin-agent-dev")]
pub use enabled::{child_env, probe_allowed, requested};
