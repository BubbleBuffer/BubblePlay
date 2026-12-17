//! Limits how fast a viewer's keyframe requests on the media socket can force keyframes.
//!
//! Keyframe requests travel in the clear, so a relay can send as many as it likes, and every
//! forced keyframe costs encoder time and a burst of bandwidth. Requests that come within
//! [`MERGE_INTERVAL`] after the last forced keyframe are merged into one that is forced when the
//! interval ends: a request is delayed, never dropped. The interval is just under the 250 ms
//! every viewer waits between its own requests (browser, Windows app and Android app), so
//! normal recovery, a retry every 250 ms, never meets it.

use std::time::{Duration, Instant};

use super::SendPolicy;

/// How soon after a forced keyframe the next one may be forced.
pub const MERGE_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Debug, Default)]
pub(super) struct KeyframeGate {
    last_forced: Option<Instant>,
    /// The reason of the first request merged since the last forced keyframe.
    deferred: Option<String>,
}

impl KeyframeGate {
    fn interval_over(&self, now: Instant) -> bool {
        self.last_forced
            .is_none_or(|at| now.saturating_duration_since(at) >= MERGE_INTERVAL)
    }

    /// A viewer asks for a keyframe: its reason when one is forced now, `None` when it is merged.
    fn request(&mut self, now: Instant, reason: String) -> Option<String> {
        if !self.interval_over(now) {
            self.deferred.get_or_insert(reason);
            return None;
        }
        self.last_forced = Some(now);
        self.deferred = None;
        Some(reason)
    }

    /// When the merged request becomes due; `None` when nothing is merged.
    fn deadline(&self) -> Option<Instant> {
        self.deferred.as_ref()?;
        self.last_forced.map(|at| at + MERGE_INTERVAL)
    }

    /// The merged request, once the interval after the last forced keyframe has ended.
    fn due(&mut self, now: Instant) -> Option<String> {
        if self.deferred.is_some() && self.interval_over(now) {
            self.last_forced = Some(now);
            return self.deferred.take();
        }
        None
    }
}

impl SendPolicy {
    /// A keyframe the viewer asked for: its reason when it is forced now. The keyframe is
    /// required from the next frame on; a merged request is forced by [`Self::due_keyframe`].
    pub fn viewer_keyframe(&mut self, now: Instant, reason: String) -> Option<String> {
        let reason = self.gate.request(now, reason)?;
        self.need_key = true;
        Some(reason)
    }

    /// The wake deadline, moved up to the end of the interval a merged request waits for.
    pub fn wake_before(&self, deadline: Instant) -> Instant {
        self.gate
            .deadline()
            .map_or(deadline, |due| deadline.min(due))
    }

    /// The merged viewer request, once its interval has ended.
    pub fn due_keyframe(&mut self, now: Instant) -> Option<String> {
        let reason = self.gate.due(now)?;
        self.need_key = true;
        Some(reason)
    }
}

/// Force the merged request once its interval has ended and wake the producer for it: on a
/// still screen nothing else would, so the delay stays bounded by the interval.
pub(super) fn wake_when_due(state: &mut super::Shared, now: Instant) {
    if let Some(reason) = state.policy.due_keyframe(now) {
        state.events.keyframe = Some(reason);
        if let Some(activity) = &state.producer_activity {
            activity.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn a_flood_of_requests_forces_one_keyframe_per_interval_and_normal_retries_never_wait() {
        let start = Instant::now();
        let mut policy = SendPolicy::new(start);
        policy.need_key = false;
        // The first request is forced at once.
        assert_eq!(
            policy.viewer_keyframe(start, "first".into()).as_deref(),
            Some("first")
        );
        assert!(policy.need_key);
        policy.need_key = false;
        // A hundred more within the interval are merged: none forced, none lost.
        for ms in 1..=100 {
            assert_eq!(
                policy.viewer_keyframe(at(start, ms), format!("flood-{ms}")),
                None
            );
        }
        assert!(!policy.need_key, "merged requests force nothing yet");
        assert_eq!(policy.due_keyframe(at(start, 199)), None);
        // The link wakes the producer at that moment, so the wait is bounded by the interval.
        let later = at(start, 5_000);
        assert_eq!(policy.wake_before(later), at(start, 200));
        // One keyframe when the interval ends, with the first merged reason.
        assert_eq!(
            policy.due_keyframe(at(start, 200)).as_deref(),
            Some("flood-1")
        );
        assert!(policy.need_key);
        assert_eq!(policy.due_keyframe(at(start, 201)), None, "merged into one");
        assert_eq!(
            policy.wake_before(later),
            later,
            "nothing merged, no early wake"
        );

        // A viewer's own retry every 250 ms is never delayed.
        let mut policy = SendPolicy::new(start);
        for n in 0..5 {
            let now = at(start, n * 250);
            assert!(
                policy.viewer_keyframe(now, "retry".into()).is_some(),
                "retry {n}"
            );
            assert_eq!(policy.due_keyframe(now), None);
        }

        // A new peer starts clean: its first request is not held back by the old one's.
        policy.reset(at(start, 1_000));
        assert!(policy
            .viewer_keyframe(at(start, 1_001), "peer".into())
            .is_some());
    }
}
