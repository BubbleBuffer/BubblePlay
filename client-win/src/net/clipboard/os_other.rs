//! Other platforms have no system clipboard here.

use super::Content;

pub(super) fn app_in_front() -> bool {
    false
}

pub(super) fn write(_: &Content) -> Result<(), ()> {
    Err(())
}

/// No clipboard, no sequence.
pub(super) fn sequence() -> u32 {
    0
}
