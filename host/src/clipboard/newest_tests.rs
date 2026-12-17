use super::*;

/// A copy made while no viewer was connected still counts as the host's latest copy when the
/// first poll of the next session only moves the baseline (its content is not sent), so a
/// client's older text no longer replaces it. A change seen in a normal poll is flagged for the
/// viewer, a reset poll and the host's own writes are not.
#[test]
fn a_copy_before_a_reset_poll_counts_and_only_a_foreign_change_is_flagged() {
    use crate::clipboard_recency::Freshness;
    let mut watcher = ClipboardWatcher::default();
    // First ever poll, something already on the clipboard: it counts, nothing is flagged.
    assert!(watcher.begin_poll(100, true, || LocalCopy::Other).is_none());
    assert!(!watcher.copied);
    assert!(!watcher.recency.accepts(Freshness::Stale));
    // A client write makes the client the newest again; then a copy during the gap.
    watcher.recency.note_client_write();
    watcher.note_own_change(101);
    assert!(watcher.begin_poll(101, true, || LocalCopy::Text).is_none());
    assert!(
        watcher.recency.accepts(Freshness::Stale),
        "own write is not a copy"
    );
    assert!(watcher.begin_poll(102, true, || LocalCopy::Text).is_none());
    assert!(!watcher.copied, "a reset only moves the baseline");
    assert!(
        !watcher.recency.accepts(Freshness::Stale),
        "the gap copy counts"
    );
    // A normal poll flags a foreign change, and not an own write.
    assert!(watcher.begin_poll(103, false, || LocalCopy::Text).is_some());
    assert!(watcher.copied);
    watcher.copied = false;
    own_write(104);
    assert!(watcher.begin_poll(104, false, || LocalCopy::Text).is_none());
    assert!(!watcher.copied);
}
