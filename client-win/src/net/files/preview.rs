//! The drag preview: while files are dragged over a spot of the PC's screen the host is told
//! where, by sealed `file-drag-preview` controls (protocol 1), as the web viewer does
//! (`createFileDragPreviewController`). Only metadata goes: the spot and a MIME hint per file.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::dest::DropPoint;
use super::FileHub;

/// Motion is sent at most this often.
const THROTTLE: Duration = Duration::from_millis(200);
/// A hover that stays still is renewed this often (the host's lease runs out after two seconds).
const RENEW: Duration = Duration::from_millis(500);
/// A control is at most this many UTF-8 bytes.
const MAX_CONTROL: usize = 8192;
const MAX_HINTS: usize = 64;
const MAX_HINT: usize = 96;

/// One drag that the host has been told about.
pub(super) struct Preview {
    id: u32,
    epoch: String,
    /// The last update, sent again to renew the lease.
    update: String,
    sent: Instant,
}

/// The wire's rule for the epoch the controls are bound to.
fn valid_epoch(epoch: &str) -> bool {
    epoch.len() == 32 && epoch.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// One to 64 hints, each printable ASCII of at most 96 bytes, else empty (unknown).
fn hints(types: &[String]) -> Vec<String> {
    let mut hints: Vec<String> = types
        .iter()
        .take(MAX_HINTS)
        .map(|hint| {
            let fine = hint.len() <= MAX_HINT && hint.bytes().all(|b| (0x21..=0x7e).contains(&b));
            if fine { hint.clone() } else { String::new() }
        })
        .collect();
    if hints.is_empty() {
        hints.push(String::new());
    }
    hints
}

pub(super) fn update_message(epoch: &str, id: u32, at: DropPoint, types: &[String]) -> String {
    let mut types = hints(types);
    let build = |types: &[String]| -> Value {
        json!({
            "type": "file-drag-preview", "protocol": 1, "epoch": epoch, "dragId": id,
            "action": "update",
            "drop": {"x": at.x, "y": at.y, "generation": at.generation,
                     "viewportRevision": at.viewport_revision},
            "types": types,
        })
    };
    if build(&types).to_string().len() > MAX_CONTROL {
        // Escaped hints can outgrow the bound; the count stays, the types go unknown.
        types = vec![String::new(); types.len()];
    }
    build(&types).to_string()
}

pub(super) fn cancel_message(epoch: &str, id: u32) -> String {
    json!({"type": "file-drag-preview", "protocol": 1, "epoch": epoch, "dragId": id,
           "action": "cancel"})
    .to_string()
}

impl FileHub {
    /// Files are dragged over `spot` of the PC's screen (with a MIME hint per item), or no
    /// longer are. Tells the host when it takes previews; nothing goes before the first
    /// update or after a cancel.
    pub fn hover(&self, spot: Option<(DropPoint, &[String])>) {
        let mut state = self.shared.lock();
        let epoch = state.bound.clone().filter(|epoch| valid_epoch(epoch));
        let usable = state.preview_capable && state.ready && !state.secure;
        let Some(((at, types), epoch)) = spot.zip(epoch).filter(|_| usable) else {
            if let Some(old) = state.preview.take() {
                state.outbound.push(cancel_message(&old.epoch, old.id));
                drop(state);
                self.shared.wake();
            }
            return;
        };
        if state.preview.as_ref().is_some_and(|old| old.epoch != epoch) {
            // A new epoch: the old drag is over, the next move starts a new one.
            if let Some(old) = state.preview.take() {
                state.outbound.push(cancel_message(&old.epoch, old.id));
            }
            return;
        }
        let id = match state.preview.as_ref().map(|old| old.id) {
            Some(id) => id,
            None => {
                state.next_preview = state.next_preview.wrapping_add(1).max(1);
                state.next_preview
            }
        };
        let fresh = state.preview.is_none();
        if fresh || state.preview.as_ref().is_some_and(|old| old.sent.elapsed() >= THROTTLE) {
            let update = update_message(&epoch, id, at, types);
            state.outbound.push(update.clone());
            state.preview = Some(Preview { id, epoch, update, sent: Instant::now() });
            drop(state);
            self.shared.wake();
        }
    }

    /// Every turn of the session loop: a hover that stays still renews its lease.
    pub(super) fn renew_preview(&self) {
        let mut state = self.shared.lock();
        let Some(preview) = state.preview.as_mut().filter(|p| p.sent.elapsed() >= RENEW) else {
            return;
        };
        preview.sent = Instant::now();
        let update = preview.update.clone();
        state.outbound.push(update);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPOCH: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn a_preview_names_the_spot_and_keeps_only_valid_hints() {
        let at = DropPoint { x: 10, y: 65535, generation: 3, viewport_revision: 2 };
        let long = "x".repeat(97);
        let types = ["image/png".to_owned(), "has space".to_owned(), long];
        let message: Value = serde_json::from_str(&update_message(EPOCH, 7, at, &types)).unwrap();
        assert_eq!(message["drop"], json!({"x": 10, "y": 65535, "generation": 3, "viewportRevision": 2}));
        assert_eq!(message["types"], json!(["image/png", "", ""]));
        assert_eq!((message["dragId"].clone(), message["epoch"].clone()), (json!(7), json!(EPOCH)));
        // No hints at all still says one unknown file; a cancel carries neither spot nor types.
        let none: Value = serde_json::from_str(&update_message(EPOCH, 7, at, &[])).unwrap();
        assert_eq!(none["types"], json!([""]));
        let cancel: Value = serde_json::from_str(&cancel_message(EPOCH, 7)).unwrap();
        assert!(cancel.get("drop").is_none() && cancel.get("types").is_none());
        assert_eq!(cancel["action"], "cancel");
        assert!(valid_epoch(EPOCH) && !valid_epoch("ABCDEF") && !valid_epoch(&EPOCH.to_uppercase()));
    }
}
