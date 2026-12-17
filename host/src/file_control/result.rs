//! The sealed `file-result` control message (`docs/architecture/relay-e2ee.md`, "File chunks").

use super::{valid_id128, ClientControl};
use crate::file_transfer::PROTOCOL_VERSION;

/// A sealed `file-result`: the receiver's own verdict on one transfer, keyed like the file
/// stream (offer id and item id for downloads, batch id and batch index for uploads).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedResult {
    pub id: String,
    pub index: u32,
    /// `Err` carries the RESULT error code.
    pub verdict: Result<(), String>,
}

/// Host -> viewer `file-result` for an upload the host received: `error` is `None` when it
/// passed its final check.
pub fn file_result_message(batch_id: &str, index: u32, error: Option<&str>) -> String {
    let mut message = serde_json::json!({
        "type": "file-result",
        "protocol": PROTOCOL_VERSION,
        "batchId": batch_id,
        "index": index,
        "ok": error.is_none(),
    });
    if let Some(error) = error {
        message["error"] = error.into();
    }
    message.to_string()
}

pub(super) fn parse(object: &serde_json::Map<String, serde_json::Value>) -> Option<ClientControl> {
    let only = ["type", "protocol", "batchId", "index", "ok", "error"];
    if object.keys().any(|key| !only.contains(&key.as_str())) {
        return None;
    }
    let id = object.get("batchId")?.as_str()?.to_owned();
    let index = u32::try_from(object.get("index")?.as_u64()?).ok()?;
    let error = match object.get("error") {
        Some(error) => Some(error.as_str()?.to_owned()),
        None => None,
    };
    let valid_code = |code: &str| {
        (1..=32).contains(&code.len())
            && code
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let verdict = match (object.get("ok")?.as_bool()?, error) {
        (true, None) => Ok(()),
        (false, Some(code)) if valid_code(&code) => Err(code),
        (false, None) => Err("unexpected".to_owned()),
        _ => return None,
    };
    valid_id128(&id).then_some(ClientControl::Result(SealedResult { id, index, verdict }))
}
