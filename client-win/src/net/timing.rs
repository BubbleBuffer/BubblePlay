//! The intervals that drive a session.

use std::time::Duration;

/// Intervals that drive the session. [`Timing::default`] holds the production
/// values from `net-api.md`; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Timing {
    /// How often the loop wakes to drain feedback, flush resets and check the stop flag.
    pub tick: Duration,
    /// Limit for each handshake step (`hello-ok`, the WebSocket upgrade, the PC's caps).
    pub handshake: Duration,
    /// Wait for `auth-host` after `auth-hello` (decision 16).
    pub auth_host: Duration,
    /// Quiet time on a socket before a `ping` is sent.
    pub heartbeat: Duration,
    /// Silence on a socket before it is declared dead.
    pub dead: Duration,
    /// Wait for the first decoded frame, per attempt (the watchdog runs twice).
    pub first_frame: Duration,
    /// Minimum gap between keyframe requests.
    pub keyframe_interval: Duration,
    /// First reconnect delay; doubles up to `backoff_max`.
    pub backoff_min: Duration,
    pub backoff_max: Duration,
    /// Recycled session (authenticated before in this run): first `auth-host` wait; each
    /// timeout multiplies the next wait by 1.5, up to `recycled_auth_max`.
    pub recycled_auth: Duration,
    pub recycled_auth_max: Duration,
    /// Total time since a loss during which an `auth-host` timeout retries instead of ending.
    pub recycled_budget: Duration,
    /// A first connect (nothing authenticated yet in this run) that only fails transiently, for
    /// instance because the relay is down, ends with its last error after this long. A session
    /// that ran before keeps reconnecting.
    pub first_connect_budget: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            tick: Duration::from_millis(25),
            handshake: Duration::from_secs(10),
            auth_host: super::phase2::AUTH_HOST_TIMEOUT,
            heartbeat: Duration::from_secs(15),
            dead: Duration::from_secs(40),
            first_frame: Duration::from_secs(5),
            keyframe_interval: Duration::from_millis(250),
            backoff_min: Duration::from_millis(250),
            backoff_max: Duration::from_secs(5),
            recycled_auth: Duration::from_secs(3),
            recycled_auth_max: Duration::from_secs(8),
            recycled_budget: Duration::from_secs(30),
            first_connect_budget: Duration::from_secs(15),
        }
    }
}
