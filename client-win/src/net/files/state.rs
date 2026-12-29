//! What the session thread, the UI and the transfer engine share: the PC's offer, the rows
//! the Files panel shows, and the sealed control messages waiting to go out.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::model::files::{DragVeil, FileDirection, FilePurpose, FileRow, FileState};

use super::preview::Preview;
use super::wire;

/// A finished download or upload row leaves the list this long after it finished.
const FINISHED_ROW: Duration = Duration::from_secs(8);

/// The shell's wake-up after the rows changed.
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

struct Entry {
    row: FileRow,
    finished: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct State {
    /// `host-capabilities.fileTransfer` is at least the protocol.
    pub(super) capable: bool,
    /// `host-capabilities.fileTransfer` is 4 or more: the host takes a batch in parts.
    pub(super) takes_parts: bool,
    /// `host-capabilities.fileDrop`: the host can drop files on a spot of its screen.
    pub(super) drop_capable: bool,
    /// `host-capabilities.fileDropPreview`: the host shows where a drag hovers.
    pub(super) preview_capable: bool,
    /// The Windows secure desktop is on screen.
    pub(super) secure: bool,
    /// Remote input is ready (the web viewer's `inputReady`).
    pub(super) ready: bool,
    pub(super) offer: Option<wire::Offer>,
    /// The chip was dismissed (or the files were downloaded) for this offer.
    pub(super) offer_hidden: bool,
    rows: Vec<Entry>,
    next_id: u64,
    /// Sealed control messages the session thread sends on the `/ws` socket.
    pub(super) outbound: Vec<String>,
    /// Log lines for the session thread, which owns the log.
    notes: Vec<String>,
    /// Files being dragged over the window, for the drop veil.
    pub(super) drag: Option<DragVeil>,
    /// The rows of the last large drop, for its progress card.
    pub(super) drop_rows: Vec<u64>,
    /// The rows of the same files sent to Downloads after the PC could not take the drop.
    pub(super) drop_saved: Vec<u64>,
    /// The drag the host was told about.
    pub(super) preview: Option<Preview>,
    pub(super) next_preview: u32,
    /// Files made for an upload (a pasted image): each goes when its row finishes.
    temp: HashMap<u64, PathBuf>,
    /// The `/ws` epoch the engine was last bound to.
    pub(super) bound: Option<String>,
    wake: Option<Wake>,
}

/// The state behind one lock.
#[derive(Clone, Default)]
pub(crate) struct Shared(Arc<Mutex<State>>);

impl Shared {
    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn set_wake(&self, wake: Wake) {
        self.lock().wake = Some(wake);
    }

    /// Tell the shell something changed. Runs with no lock held.
    pub(crate) fn wake(&self) {
        let wake = self.lock().wake.clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    pub(crate) fn note(&self, line: String) {
        self.lock().notes.push(line);
    }

    pub(crate) fn take_notes(&self) -> Vec<String> {
        std::mem::take(&mut self.lock().notes)
    }

    pub(crate) fn push_outbound(&self, message: String) {
        self.lock().outbound.push(message);
    }

    /// Control messages are still waiting for the session thread.
    pub(crate) fn outbound_pending(&self) -> bool {
        !self.lock().outbound.is_empty()
    }

    pub(crate) fn take_outbound(&self) -> Vec<String> {
        std::mem::take(&mut self.lock().outbound)
    }

    pub(crate) fn add_row(
        &self,
        direction: FileDirection,
        name: String,
        size: u64,
        purpose: FilePurpose,
    ) -> u64 {
        let mut state = self.lock();
        state.next_id += 1;
        let id = state.next_id;
        let row = FileRow {
            id,
            direction,
            name,
            size,
            bytes: 0,
            state: FileState::Queued,
            error: None,
            purpose,
        };
        state.rows.push(Entry {
            row,
            finished: None,
        });
        id
    }

    /// The row sends a file made for it; the file is deleted when the row finishes.
    pub(crate) fn mark_temp(&self, id: u64, path: PathBuf) {
        self.lock().temp.insert(id, path);
    }

    /// Change one row; a row that finished starts its sweep timer. Wakes the shell.
    pub(crate) fn update(&self, id: u64, change: impl FnOnce(&mut FileRow)) {
        let mut gone = None;
        {
            let mut guard = self.lock();
            let state = &mut *guard;
            if let Some(entry) = state.rows.iter_mut().find(|entry| entry.row.id == id) {
                change(&mut entry.row);
                if entry.row.state.finished() {
                    entry.finished.get_or_insert_with(Instant::now);
                    gone = state.temp.remove(&id);
                }
            }
        }
        if let Some(path) = gone {
            let _removed = std::fs::remove_file(&path)
                .and_then(|()| path.parent().map_or(Ok(()), std::fs::remove_dir));
        }
        self.wake();
    }

    pub(crate) fn fail(&self, id: u64, code: &str) {
        self.update(id, |row| {
            if !row.state.finished() {
                row.state = FileState::Failed;
                row.error = Some(code.to_owned());
            }
        });
    }

    pub(crate) fn state_of(&self, id: u64) -> Option<FileState> {
        let state = self.lock();
        state
            .rows
            .iter()
            .find(|entry| entry.row.id == id)
            .map(|entry| entry.row.state)
    }

    /// Remove a row that finished.
    pub(crate) fn dismiss(&self, id: u64) {
        self.lock()
            .rows
            .retain(|entry| entry.row.id != id || !entry.row.state.finished());
        self.wake();
    }

    /// The rows to show: finished ones that waited long enough are gone.
    pub(crate) fn rows(&self) -> Vec<FileRow> {
        let mut state = self.lock();
        state
            .rows
            .retain(|entry| entry.finished.is_none_or(|at| at.elapsed() < FINISHED_ROW));
        state.rows.iter().map(|entry| entry.row.clone()).collect()
    }
}
