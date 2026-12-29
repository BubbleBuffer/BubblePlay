//! What the host offers for download: `file-offer`, and `file-offer-more` with the rest of a long one.

use serde::{Deserialize, Serialize};

use crate::file_transfer::PROTOCOL_VERSION;

/// Signaling `file-offer` (host -> client on `/ws`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileOfferItem {
    pub id: u32,
    pub name: String,
    pub size: u64,
    pub mime: String,
    #[serde(rename = "mtimeMs")]
    pub mtime_ms: u64,
    /// SHA-256 of the file, 64 lowercase hex digits. The viewer verifies the download against it.
    pub sha256: String,
}

pub fn file_offer_message(offer_id: &str, items: &[FileOfferItem], source: &str) -> String {
    serde_json::json!({
        "type": "file-offer",
        "protocol": PROTOCOL_VERSION,
        "offerId": offer_id,
        "items": items,
        "source": source,
    })
    .to_string()
}

/// Further items of the same offer; `from` is how many were sent before them.
pub fn file_offer_more_message(offer_id: &str, from: usize, items: &[FileOfferItem]) -> String {
    serde_json::json!({
        "type": "file-offer-more", "protocol": PROTOCOL_VERSION, "offerId": offer_id,
        "from": from, "items": items,
    })
    .to_string()
}
