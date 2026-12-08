//! Native clipboard operations behind the worker thread, replaceable in tests.

use crate::clipboard::{self, ClipboardContent, ClipboardWatcher};
use crate::clipboard_recency::Freshness;

/// Native clipboard operations, replaceable in tests.
pub(crate) trait ClipboardBackend: Send + 'static {
    fn poll(&mut self, watcher: &mut ClipboardWatcher, reset: bool) -> Option<ClipboardContent>;
    /// Returns the clipboard sequence number after a successful write.
    fn write(&mut self, text: &str) -> anyhow::Result<u32>;
    /// Whether client text may replace the host clipboard (the latest copy wins).
    fn accepts(&mut self, watcher: &mut ClipboardWatcher, freshness: Freshness) -> bool {
        watcher.recency.accepts(freshness)
    }
}

pub(crate) struct SystemBackend;

impl ClipboardBackend for SystemBackend {
    fn poll(&mut self, watcher: &mut ClipboardWatcher, reset: bool) -> Option<ClipboardContent> {
        watcher.poll(reset)
    }

    fn write(&mut self, text: &str) -> anyhow::Result<u32> {
        clipboard::set_text(text)
    }

    fn accepts(&mut self, watcher: &mut ClipboardWatcher, freshness: Freshness) -> bool {
        watcher.note_unseen_change();
        watcher.recency.accepts(freshness)
    }
}
