//! Hooks for the end-to-end tests (e2e/), compiled only with the cargo feature `test-hooks`. A shipped build has
//! neither the code nor the switch names in it (package.yml checks the binaries).

use std::time::Duration;

/// How long a pairing window stays open. With the feature, `BUBBLEPLAY_TEST_PAIR_WINDOW_S` shortens it, so the
/// expired-code test does not wait five minutes.
#[cfg(feature = "test-hooks")]
pub fn pair_window(normal: Duration) -> Duration {
    std::env::var("BUBBLEPLAY_TEST_PAIR_WINDOW_S")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .map_or(normal, Duration::from_secs)
}

#[cfg(not(feature = "test-hooks"))]
pub const fn pair_window(normal: Duration) -> Duration {
    normal
}
