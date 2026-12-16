//! What the Files panel shows and what it can ask for. The PC's offer and the transfer rows are
//! the web viewer's (`file-ui.js`): an offer chip, one row per file with a progress bar, and
//! Cancel (running) or Dismiss (finished). Error codes are the protocol's; the screen words them.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileDirection {
    /// A file going to the PC.
    Up,
    /// A file coming from the PC.
    Down,
}

/// The web's row states: queued, connecting, active, verifying, done, failed, cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileState {
    Queued,
    Connecting,
    Active,
    Verifying,
    Done,
    Failed,
    Cancelled,
}

impl FileState {
    /// Done, failed or cancelled: the row only waits to be dismissed.
    pub fn finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

/// Why a file goes to the PC: picked (saved in its Downloads), pasted with Ctrl+V (saved and pasted
/// there) or dropped on a spot of the PC's screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilePurpose {
    #[default]
    Save,
    Paste,
    Drop,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileRow {
    pub id: u64,
    pub direction: FileDirection,
    pub name: String,
    pub size: u64,
    /// Bytes the other side has confirmed (upload) or this side has received (download).
    pub bytes: u64,
    pub state: FileState,
    /// The protocol's error code of a failed row.
    pub error: Option<String>,
    #[serde(default)]
    pub purpose: FilePurpose,
}

/// What the drop veil says while files are dragged over the window (the web viewer's
/// `showDropHint`): saved in Downloads, dropped on this spot of the PC's screen, or not yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DragMode {
    Save,
    Drop,
    Blocked,
}

/// Files dragged over the session window. `count` is every item dragged, folders included;
/// `x` and `y` are where the pointer is, in physical pixels of the window.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DragVeil {
    pub mode: DragMode,
    pub count: u32,
    pub x: f32,
    pub y: f32,
}

/// Where a large drop stands (the web viewer's `largeDropStatus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DropPhase {
    Sending,
    Attaching,
    /// The PC could not take the drop; the files are being saved in its Downloads instead.
    Saving,
    /// Every file of the drop was saved in the PC's Downloads instead.
    Saved,
    Done,
    Failed,
    Cancelled,
}

/// A drop of 10 MiB or more: sent bytes of its files, and how it ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DropProgress {
    pub phase: DropPhase,
    /// Every row of the drop has finished: the card offers Dismiss instead of Cancel.
    pub terminal: bool,
    pub count: u32,
    pub bytes: u64,
    pub total: u64,
    /// The protocol's error code of the first failed file.
    pub error: Option<String>,
    /// Files saved in the PC's Downloads after the PC could not take the drop.
    pub saved: u32,
}

/// The files the PC offers: "{count} files from PC · {size}".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileOffer {
    pub count: u32,
    pub bytes: u64,
}

/// The Files strip button's state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FilesState {
    /// The host has file transfer (the strip button exists).
    #[serde(default)]
    pub capable: bool,
    /// Files can be sent and downloaded right now: capable, not on the secure desktop and
    /// remote input is ready.
    #[serde(default)]
    pub available: bool,
    /// Why they cannot, as the web viewer words it.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub offer: Option<FileOffer>,
    #[serde(default)]
    pub rows: Vec<FileRow>,
    /// Files are being dragged over the window.
    #[serde(default)]
    pub drag: Option<DragVeil>,
    /// A large drop is on its way or just ended.
    #[serde(default)]
    pub drop_progress: Option<DropProgress>,
}

/// What the Files panel can ask for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FileAction {
    /// Send these files (chosen in the Windows file picker) to the PC.
    Send { paths: Vec<String> },
    /// Download everything the PC offers.
    Download,
    /// Hide the offer chip.
    DismissOffer,
    /// Stop a running transfer.
    Cancel { id: u64 },
    /// Remove a finished row.
    Dismiss { id: u64 },
    /// Stop the large drop that is running.
    CancelDrop,
    /// Hide the card of the large drop that ended.
    DismissDrop,
}
