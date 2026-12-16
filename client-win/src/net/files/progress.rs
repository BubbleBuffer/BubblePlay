//! Where a large drop stands, as the web viewer's `largeDropStatus` words it from the rows of
//! the drop: sending (ACKed bytes of the total), attaching (every byte is there, the PC app has
//! not accepted yet), done, failed or cancelled. A drop the PC could not take is sent to its
//! Downloads instead; the card then follows those copies: saving, saved, or why they failed.

use crate::model::files::{DropPhase, DropProgress, FileRow, FileState};

/// A drop of at least this many bytes (folders left out) gets a progress card.
pub(super) const LARGE_DROP: u64 = 10 * 1024 * 1024;

/// `rows` are the files of the drop; `saved` are their copies sent to the PC's Downloads after
/// the PC could not take the drop (empty when it could, or when nothing was sent instead).
pub(super) fn progress(rows: &[FileRow], saved: &[FileRow]) -> DropProgress {
    if saved.is_empty() {
        return dropped(rows);
    }
    let failed = saved.iter().find(|row| row.state == FileState::Failed);
    let terminal = saved.iter().all(|row| row.state.finished());
    let phase = if !terminal {
        DropPhase::Saving
    } else if failed.is_some() {
        DropPhase::Failed
    } else if saved.iter().any(|row| row.state == FileState::Cancelled) {
        DropPhase::Cancelled
    } else {
        DropPhase::Saved
    };
    DropProgress {
        phase,
        terminal,
        count: rows.len() as u32,
        bytes: saved.iter().map(|row| row.bytes.min(row.size)).sum(),
        total: saved.iter().map(|row| row.size).sum(),
        error: failed.and_then(|row| row.error.clone()),
        saved: saved
            .iter()
            .filter(|row| row.state == FileState::Done)
            .count() as u32,
    }
}

fn dropped(rows: &[FileRow]) -> DropProgress {
    let total: u64 = rows.iter().map(|row| row.size).sum();
    let bytes: u64 = rows.iter().map(|row| row.bytes.min(row.size)).sum();
    let failed = rows.iter().find(|row| row.state == FileState::Failed);
    let terminal = rows.iter().all(|row| row.state.finished());
    let phase = if failed.is_some() {
        DropPhase::Failed
    } else if rows.iter().any(|row| row.state == FileState::Cancelled) {
        DropPhase::Cancelled
    } else if terminal {
        DropPhase::Done
    } else if bytes == total
        && rows
            .iter()
            .all(|row| matches!(row.state, FileState::Verifying | FileState::Done))
    {
        DropPhase::Attaching
    } else {
        DropPhase::Sending
    };
    DropProgress {
        phase,
        terminal,
        count: rows.len() as u32,
        bytes,
        total,
        error: failed.and_then(|row| row.error.clone()),
        saved: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::files::{FileDirection, FilePurpose};

    fn row(size: u64, bytes: u64, state: FileState) -> FileRow {
        FileRow {
            id: 1,
            direction: FileDirection::Up,
            name: "f".into(),
            size,
            bytes,
            state,
            error: (state == FileState::Failed).then(|| "unreadable".to_owned()),
            purpose: FilePurpose::Drop,
        }
    }

    #[test]
    fn a_large_drop_goes_from_sending_to_attaching_to_done_like_the_web_viewer() {
        let progress = |rows: &[FileRow]| progress(rows, &[]);
        let phase = |rows: &[FileRow]| progress(rows).phase;
        let active = row(100, 40, FileState::Active);
        assert_eq!(phase(std::slice::from_ref(&active)), DropPhase::Sending);
        // Every byte is acknowledged but the PC app has not accepted: not done yet.
        let waiting = [row(100, 100, FileState::Verifying), row(50, 50, FileState::Done)];
        assert_eq!(phase(&waiting), DropPhase::Attaching);
        assert!(!progress(&waiting).terminal);
        let done = [row(100, 100, FileState::Done), row(50, 50, FileState::Done)];
        assert_eq!((phase(&done), progress(&done).terminal), (DropPhase::Done, true));
        // A failed file shows its error even while the others still run.
        let failed = [row(100, 0, FileState::Failed), active];
        let shown = progress(&failed);
        assert_eq!((shown.phase, shown.error.as_deref()), (DropPhase::Failed, Some("unreadable")));
        assert!(!shown.terminal);
        assert_eq!(phase(&[row(100, 10, FileState::Cancelled)]), DropPhase::Cancelled);
    }

    #[test]
    fn a_drop_the_pc_could_not_take_follows_its_copies_in_downloads() {
        // The drop's own rows failed, but the card never shows that while the copies run, and
        // says what became of them afterwards.
        let dropped = [row(100, 0, FileState::Failed), row(50, 0, FileState::Failed)];
        let copy = |state, bytes| FileRow {
            purpose: FilePurpose::Save,
            ..row(100, bytes, state)
        };
        let shown = |saved: &[FileRow]| progress(&dropped, saved);
        let running = shown(&[copy(FileState::Done, 100), copy(FileState::Active, 20)]);
        assert_eq!(
            (running.phase, running.terminal, running.error),
            (DropPhase::Saving, false, None)
        );
        assert_eq!((running.bytes, running.total), (120, 200));
        let all = shown(&[copy(FileState::Done, 100), copy(FileState::Done, 100)]);
        assert_eq!(
            (all.phase, all.terminal, all.saved, all.count),
            (DropPhase::Saved, true, 2, 2)
        );
        let some = shown(&[copy(FileState::Done, 100), copy(FileState::Failed, 0)]);
        assert_eq!(
            (some.phase, some.saved, some.error.as_deref()),
            (DropPhase::Failed, 1, Some("unreadable"))
        );
    }
}
