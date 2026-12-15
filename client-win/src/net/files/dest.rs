//! Where a batch of files going to the PC ends up: its Downloads folder, its clipboard (pasted) or
//! a spot on its screen (dropped), as the web viewer's `purpose` and `drop` fields say.

use crate::model::files::FilePurpose;

/// Keeps the picture's view still while a drop is on its way to the PC: the PC checks the view the
/// point was taken in when the first offer arrives, and the offer follows the drop after the files
/// are read. Let go of at the PC's first ACCEPT, or when the drop ends or fails (by dropping it).
pub struct ViewHold(Option<Box<dyn FnOnce() + Send>>);

impl ViewHold {
    pub fn new(release: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(release)))
    }
}

impl Drop for ViewHold {
    fn drop(&mut self) {
        if let Some(release) = self.0.take() {
            release();
        }
    }
}

/// The spot of a drop: sixteen-bit fractions of the PC's desktop and the view the picture had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropPoint {
    pub x: u16,
    pub y: u16,
    /// The media generation of the picture shown, never 0.
    pub generation: u32,
    /// The sharp zoom view of that picture.
    pub viewport_revision: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dest {
    Save,
    Paste,
    Drop(DropPoint),
}

impl Dest {
    pub(crate) fn purpose(self) -> &'static str {
        match self {
            Self::Save => "save",
            Self::Paste => "paste",
            Self::Drop(_) => "drop",
        }
    }

    pub(crate) fn point(self) -> Option<DropPoint> {
        match self {
            Self::Drop(point) => Some(point),
            _ => None,
        }
    }

    pub(crate) fn row_purpose(self) -> FilePurpose {
        match self {
            Self::Save => FilePurpose::Save,
            Self::Paste => FilePurpose::Paste,
            Self::Drop(_) => FilePurpose::Drop,
        }
    }
}
