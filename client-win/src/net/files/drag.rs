//! What files dragged over the session window and pasted into it add to the hub: the veil, the
//! card of a large drop, a drop the stream cannot take yet, and a pasted image.

use std::path::PathBuf;

use crate::model::files::{DragVeil, DropPhase, DropProgress, FileDirection, FilePurpose, FileRow};

use super::progress::{progress, LARGE_DROP};
use super::{pasted, upload, Cmd, Dest, FileHub};

impl FileHub {
    /// Files are dragged over the window (or no longer are): the veil follows.
    pub fn set_drag(&self, veil: Option<DragVeil>) {
        {
            let mut state = self.shared.lock();
            if state.drag == veil {
                return;
            }
            state.drag = veil;
        }
        self.shared.wake();
    }

    /// The card of the last large drop, until its rows are gone or the connection was lost.
    pub(super) fn drop_card(&self, rows: &[FileRow]) -> Option<DropProgress> {
        let mut guard = self.shared.lock();
        let state = &mut *guard;
        let pick = |ids: &[u64]| -> Vec<FileRow> {
            rows.iter().filter(|row| ids.contains(&row.id)).cloned().collect()
        };
        let mine = pick(&state.drop_rows);
        let saved = pick(&state.drop_saved);
        let lost = mine.iter().any(|row| row.error.as_deref() == Some("disconnected"));
        if state.drop_rows.is_empty()
            || mine.len() != state.drop_rows.len()
            || saved.len() != state.drop_saved.len()
            || lost
        {
            state.drop_rows.clear();
            state.drop_saved.clear();
            return None;
        }
        let shown = progress(&mine, &saved);
        // A small drop that went well needs no card; one that failed, or that was saved in
        // Downloads instead, always says so.
        if shown.total < LARGE_DROP && !matches!(shown.phase, DropPhase::Failed | DropPhase::Saved)
        {
            if shown.terminal {
                state.drop_rows.clear();
            }
            return None;
        }
        Some(shown)
    }

    /// Remember the rows of a drop: a large one gets a card, any one gets it when it fails.
    pub(super) fn note_drop(&self, rows: Vec<u64>) {
        if !rows.is_empty() {
            let mut state = self.shared.lock();
            state.drop_rows = rows;
            state.drop_saved.clear();
        }
    }

    /// Stops what is left of the large drop; the PC drops the batch.
    pub(super) fn cancel_drop(&self) {
        let rows = self.shared.rows();
        let ids = self.drop_ids();
        for row in rows.iter().filter(|row| ids.contains(&row.id) && !row.state.finished()) {
            self.send(Cmd::Cancel(row.id));
        }
    }

    /// The rows of the drop and, when the PC could not take it, of its copies in Downloads.
    fn drop_ids(&self) -> Vec<u64> {
        let state = self.shared.lock();
        state.drop_rows.iter().chain(&state.drop_saved).copied().collect()
    }

    /// The rows the panel lists: the files of a drop that was saved in Downloads instead are
    /// there once, under their saved rows, not also as failed drop rows.
    pub(super) fn listed(&self, mut rows: Vec<FileRow>) -> Vec<FileRow> {
        let state = self.shared.lock();
        if !state.drop_saved.is_empty() {
            rows.retain(|row| !state.drop_rows.contains(&row.id));
        }
        rows
    }

    /// Hides the card of the large drop that ended.
    pub(super) fn dismiss_drop(&self) {
        let ids = {
            let mut state = self.shared.lock();
            let mut ids = std::mem::take(&mut state.drop_rows);
            ids.append(&mut state.drop_saved);
            ids
        };
        for id in ids {
            self.shared.dismiss(id);
        }
    }

    /// Files let go where the stream cannot take them yet: a failed row each, as the web viewer
    /// shows for `rejectUpload`.
    pub fn reject_drop(&self, paths: Vec<PathBuf>, code: &str) {
        for path in paths.into_iter().filter(|path| path.is_file()) {
            let size = std::fs::metadata(&path).map_or(0, |meta| meta.len());
            let row = self.shared.add_row(
                FileDirection::Up,
                upload::upload_name(&path),
                size,
                FilePurpose::Drop,
            );
            self.shared.fail(row, code);
        }
    }

    /// An image taken from the clipboard with Ctrl+V: the PC saves and pastes it.
    pub fn paste_image(&self, png: &[u8]) {
        if !self.ready() {
            return;
        }
        if let Some(path) = pasted::write_image(png) {
            self.send_files(vec![path.to_string_lossy().into_owned()], Dest::Paste);
        }
    }
}
