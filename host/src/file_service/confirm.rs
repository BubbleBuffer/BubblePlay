//! The sealed `file-result` of a download (`docs/architecture/relay-e2ee.md`, "File chunks"):
//! in a sealed session the viewer says over the sealed control channel how each file ended. A
//! download counts as delivered only on its sealed `ok`; the clear RESULT on the file socket is
//! a hint. With no sealed result 30 seconds after the clear `ok`, or after the socket closed
//! following DONE, the download ends as not confirmed.

use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(super) const WAIT: Duration = Duration::from_secs(30);
/// Sealed results kept for downloads that have not asked yet.
const KEPT: usize = 64;

/// The pair the file stream key uses: offer id and item id.
pub(super) type Key = (String, u32);

/// The viewer's verdict: `Err` is its RESULT error code.
pub(super) type Verdict = Result<(), String>;

#[derive(Default)]
pub(super) struct Confirm {
    /// Sealed downloads under way, before their clear RESULT.
    active: Vec<Key>,
    /// Sealed results that arrived before the clear RESULT.
    arrived: HashMap<Key, Verdict>,
    /// Downloads past their clear RESULT `ok` (or the close after DONE), waiting for the sealed one.
    waiting: Vec<(Key, Instant)>,
}

impl Confirm {
    /// A sealed download starts.
    pub(super) fn begin(&mut self, key: Key) {
        self.end(&key);
        self.active.push(key);
    }

    /// The download ended without needing a sealed result (failed, cancelled, aborted).
    pub(super) fn end(&mut self, key: &Key) {
        self.active.retain(|active| active != key);
        self.arrived.remove(key);
        self.waiting.retain(|(waiting, _)| waiting != key);
    }

    /// The clear RESULT `ok` came (or the socket closed after DONE): the sealed verdict if it is
    /// already here, otherwise the download waits for it.
    pub(super) fn wait_for(&mut self, key: Key, now: Instant) -> Option<Verdict> {
        self.active.retain(|active| *active != key);
        let early = self.arrived.remove(&key);
        if early.is_none() {
            self.waiting.push((key, now));
        }
        early
    }

    /// A sealed result arrived: `Some` when a download was waiting for it. One for a download
    /// under way is kept for its clear RESULT; an unmatched or duplicate one is ignored.
    pub(super) fn arrive(&mut self, key: Key, verdict: Verdict) -> Option<Verdict> {
        if let Some(at) = self.waiting.iter().position(|(waiting, _)| *waiting == key) {
            self.waiting.remove(at);
            return Some(verdict);
        }
        if self.active.contains(&key) && self.arrived.len() < KEPT {
            self.arrived.entry(key).or_insert(verdict);
        }
        None
    }

    /// Downloads whose 30 seconds are over.
    pub(super) fn expired(&mut self, now: Instant) -> usize {
        let before = self.waiting.len();
        self.waiting
            .retain(|(_, since)| now.saturating_duration_since(*since) < WAIT);
        before - self.waiting.len()
    }
}
