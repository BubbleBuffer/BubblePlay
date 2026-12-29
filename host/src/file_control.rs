//! The sealed control messages of the file channel (viewer -> host `file-batch` and
//! `file-request`, host -> viewer `file-batch-ack`) and the id helpers they share with the
//! file packets. The host enforces them in `file_auth`; see `docs/architecture/file-transfer.md`.

mod offer;
mod result;
pub use offer::{file_offer_message, file_offer_more_message, FileOfferItem};
pub use result::{file_result_message, SealedResult};

use crate::file_transfer::{
    DropPoint, Purpose, MAX_FILE_BYTES, MAX_MIME_BYTES, MAX_NAME_BYTES, PROTOCOL_VERSION,
    SHA256_BYTES,
};

/// A batch or offer id: 32 lowercase hex digits.
pub fn valid_id128(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A fixed id for tests.
#[cfg(test)]
pub fn test_id(n: u32) -> String {
    format!("{n:032x}")
}

/// A fresh random batch/offer id (128 bits, from the OS generator).
pub fn random_id128() -> String {
    use rand_core::{OsRng, RngCore};
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    to_hex(&bytes)
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parse_sha256_hex(text: &str) -> Option<[u8; SHA256_BYTES]> {
    if text.len() != SHA256_BYTES * 2
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut out = [0u8; SHA256_BYTES];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(out)
}

// --- sealed control messages (client -> host) ----------------------------------------------------

/// Largest `file-batch` text the host parses (64 files with names of up to 1024 bytes).
pub const MAX_BATCH_TEXT_BYTES: usize = 192 * 1024;

/// One announced file: the host accepts exactly these bytes for it, nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnouncedFile {
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub mtime_ms: u64,
    pub sha256: [u8; SHA256_BYTES],
}

/// Client -> host `file-batch`, sent over the sealed control channel before the batch's
/// OFFER packets use the file socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchAnnouncement {
    pub batch_id: String,
    pub purpose: Purpose,
    pub drop: Option<DropPoint>,
    pub files: Vec<AnnouncedFile>,
}

/// Client -> host `file-request`: the viewer asks for these items of a host offer; the
/// host answers only REQUEST packets that this authorizes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadRequest {
    pub offer_id: String,
    pub ids: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientControl {
    Batch(BatchAnnouncement),
    BatchPart {
        part: BatchAnnouncement,
        from: usize,
        total: usize,
    },
    Request(DownloadRequest),
    /// `file-batch-cancel`: the viewer gave up on this batch.
    Cancel(String),
    /// The viewer's sealed `file-result` for a download it received.
    Result(SealedResult),
    /// A `file-batch` announced under another protocol version: refused with `version-mismatch`,
    /// answered in the viewer's own version so that viewer can read the refusal.
    Mismatch(VersionMismatch),
}

/// The batch of a viewer that speaks another protocol version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionMismatch {
    pub batch_id: String,
    pub protocol: u8,
}

impl VersionMismatch {
    /// The refusal, in the viewer's own protocol version so that viewer can read it.
    pub fn ack(&self) -> String {
        tracing::warn!(
            protocol = self.protocol,
            "file batch refused: other protocol version"
        );
        file_batch_ack_message_for(self.protocol, &self.batch_id, Some(ERR_VERSION_MISMATCH))
    }
}

/// The `file-batch-ack` error for a viewer that speaks another file protocol version.
pub const ERR_VERSION_MISMATCH: &str = "version-mismatch";

/// A file control (`file-*`) from a viewer on another protocol version. Only a `file-batch`
/// can be answered (see `Mismatch`); the rest, such as a v2 `file-batch-cancel`, are ignored.
fn is_other_version_file_control(text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    let kind = value.get("type").and_then(serde_json::Value::as_str);
    let protocol = value.get("protocol").and_then(serde_json::Value::as_u64);
    kind.is_some_and(|kind| kind.starts_with("file-"))
        && protocol.is_some_and(|protocol| protocol != u64::from(PROTOCOL_VERSION))
}

/// Logs a sealed control text that matched no known message: quietly at debug for an older or
/// newer file protocol, as a warning for anything else.
pub fn log_unparsable_signal(error: &serde_json::Error, text: &str) {
    if is_other_version_file_control(text) {
        tracing::debug!("ignoring file control from another protocol version");
    } else {
        tracing::warn!(%error, bytes = text.len(), "ignoring unparsable signal message");
    }
}

fn parse_batch(object: &serde_json::Map<String, serde_json::Value>) -> Option<ClientControl> {
    let only = [
        "type", "protocol", "batchId", "purpose", "drop", "files", "from", "total",
    ];
    if object.keys().any(|key| !only.contains(&key.as_str())) {
        return None;
    }
    let batch_id = object.get("batchId")?.as_str()?.to_owned();
    let purpose: Purpose = serde_json::from_value(object.get("purpose")?.clone()).ok()?;
    let drop: Option<DropPoint> = match object.get("drop") {
        Some(point) => Some(serde_json::from_value(point.clone()).ok()?),
        None => None,
    };
    let list = object.get("files")?.as_array()?;
    if !valid_id128(&batch_id)
        || list.is_empty()
        || (purpose == Purpose::Drop) != drop.is_some()
        || drop.is_some_and(|point| point.generation == 0)
    {
        return None;
    }
    let range = match (object.get("from"), object.get("total")) {
        (None, None) => None,
        (Some(from), Some(total)) => {
            let from = usize::try_from(from.as_u64()?).ok()?;
            let total = usize::try_from(total.as_u64()?).ok()?;
            if from.checked_add(list.len())? > total {
                return None;
            }
            Some((from, total))
        }
        _ => return None,
    };
    let files = list
        .iter()
        .map(announced_file)
        .collect::<Option<Vec<_>>>()?;
    let part = BatchAnnouncement {
        batch_id,
        purpose,
        drop,
        files,
    };
    Some(match range {
        Some((from, total)) => ClientControl::BatchPart { part, from, total },
        None => ClientControl::Batch(part),
    })
}

/// Parses a decrypted control text; `None` when it is not a file control or is malformed.
pub fn parse_client_control(text: &str) -> Option<ClientControl> {
    if !text.contains("\"file-") || text.len() > MAX_BATCH_TEXT_BYTES {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let object = value.as_object()?;
    let protocol = object.get("protocol")?.as_u64()?;
    if protocol != u64::from(PROTOCOL_VERSION) {
        // Only an announcement can be answered: the viewer waits for its ack.
        if object.get("type")?.as_str()? != "file-batch" {
            return None;
        }
        let batch_id = object.get("batchId")?.as_str()?;
        return (valid_id128(batch_id) && (1..=255).contains(&protocol)).then(|| {
            ClientControl::Mismatch(VersionMismatch {
                batch_id: batch_id.to_owned(),
                protocol: protocol as u8,
            })
        });
    }
    match object.get("type")?.as_str()? {
        "file-batch" => parse_batch(object),
        "file-batch-cancel" => {
            if object
                .keys()
                .any(|key| !["type", "protocol", "batchId"].contains(&key.as_str()))
            {
                return None;
            }
            let batch_id = object.get("batchId")?.as_str()?;
            valid_id128(batch_id).then(|| ClientControl::Cancel(batch_id.to_owned()))
        }
        "file-request" => {
            let only = ["type", "protocol", "offerId", "ids"];
            if object.keys().any(|key| !only.contains(&key.as_str())) {
                return None;
            }
            let offer_id = object.get("offerId")?.as_str()?.to_owned();
            let list = object.get("ids")?.as_array()?;
            if !valid_id128(&offer_id) || list.is_empty() {
                return None;
            }
            let ids = list
                .iter()
                .map(|id| id.as_u64().and_then(|id| u32::try_from(id).ok()))
                .collect::<Option<Vec<u32>>>()?;
            Some(ClientControl::Request(DownloadRequest { offer_id, ids }))
        }
        "file-result" => result::parse(object),
        _ => None,
    }
}

/// One entry of a `file-batch` file list: all five fields, nothing else.
fn announced_file(entry: &serde_json::Value) -> Option<AnnouncedFile> {
    let entry = entry.as_object()?;
    if entry
        .keys()
        .any(|key| !["name", "size", "mime", "mtimeMs", "sha256"].contains(&key.as_str()))
    {
        return None;
    }
    let name = entry.get("name")?.as_str()?.to_owned();
    let size = entry.get("size")?.as_u64()?;
    let mime = entry.get("mime")?.as_str()?.to_owned();
    let mtime_ms = entry.get("mtimeMs")?.as_u64()?;
    let sha256 = parse_sha256_hex(entry.get("sha256")?.as_str()?)?;
    if name.is_empty()
        || name.len() > MAX_NAME_BYTES
        || size > MAX_FILE_BYTES
        || mime.len() > MAX_MIME_BYTES
    {
        return None;
    }
    Some(AnnouncedFile {
        name,
        size,
        mime,
        mtime_ms,
        sha256,
    })
}

/// Host -> client `file-batch-ack`: the batch was admitted (`error` absent) or refused.
pub fn file_batch_ack_message(batch_id: &str, error: Option<&str>) -> String {
    file_batch_ack_message_for(PROTOCOL_VERSION, batch_id, error)
}

/// The ack in the protocol version of the viewer that announced the batch.
pub fn file_batch_ack_message_for(protocol: u8, batch_id: &str, error: Option<&str>) -> String {
    let mut message = serde_json::json!({
        "type": "file-batch-ack",
        "protocol": protocol,
        "batchId": batch_id,
        "ok": error.is_none(),
    });
    if let Some(error) = error {
        message["error"] = error.into();
    }
    message.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../fixtures/file-transfer-contract.json")).unwrap()
    }

    #[test]
    fn a_sealed_file_result_parses_only_when_well_formed() {
        let id = test_id(7);
        let good = file_result_message(&id, 2, None);
        let failed = file_result_message(&id, 2, Some("hash-mismatch"));
        let parse = |text: &str| match parse_client_control(text) {
            Some(ClientControl::Result(result)) => Some((result.id, result.index, result.verdict)),
            _ => None,
        };
        assert_eq!(parse(&good), Some((id.clone(), 2, Ok(()))));
        assert_eq!(
            parse(&failed),
            Some((id.clone(), 2, Err("hash-mismatch".into())))
        );
        for bad in [
            good.replace(&id, "short"),
            good.replace("\"protocol\":3", "\"protocol\":2"),
            failed.replace("\"ok\":false", "\"ok\":true"),
            failed.replace("hash-mismatch", "Not Valid!"),
            good.replace("\"index\":2", "\"index\":-1"),
            good.replace("}", ",\"extra\":1}"),
        ] {
            assert_eq!(parse(&bad), None, "{bad}");
        }
    }

    #[test]
    fn fixture_sealed_control_messages() {
        let contract = fixture();
        let signaling = &contract["signaling"];
        for case in signaling["fileBatch"]["cases"].as_array().unwrap() {
            let text = case["text"].as_str().unwrap();
            let parsed = matches!(
                parse_client_control(text),
                Some(ClientControl::Batch(_) | ClientControl::BatchPart { .. })
            );
            assert_eq!(parsed, case["accepted"].as_bool().unwrap(), "{text}");
        }
        for case in signaling["fileBatchCancel"]["cases"].as_array().unwrap() {
            let text = case["text"].as_str().unwrap();
            let parsed = matches!(parse_client_control(text), Some(ClientControl::Cancel(_)));
            assert_eq!(parsed, case["accepted"].as_bool().unwrap(), "{text}");
        }
        for case in signaling["fileRequest"]["cases"].as_array().unwrap() {
            let text = case["text"].as_str().unwrap();
            let parsed = matches!(parse_client_control(text), Some(ClientControl::Request(_)));
            assert_eq!(parsed, case["accepted"].as_bool().unwrap(), "{text}");
        }
        for case in signaling["fileBatchVersionMismatch"]["cases"]
            .as_array()
            .unwrap()
        {
            let Some(ClientControl::Mismatch(mismatch)) =
                parse_client_control(case["text"].as_str().unwrap())
            else {
                panic!("not refused as a version mismatch: {}", case["text"]);
            };
            let ack = mismatch.ack();
            assert_eq!(
                serde_json::from_str::<Value>(&ack).unwrap(),
                serde_json::from_str::<Value>(case["ack"].as_str().unwrap()).unwrap()
            );
        }
        for case in signaling["fileBatchAck"]["cases"].as_array().unwrap() {
            let wire: Value = serde_json::from_str(case["text"].as_str().unwrap()).unwrap();
            let ours =
                file_batch_ack_message(wire["batchId"].as_str().unwrap(), wire["error"].as_str());
            assert_eq!(serde_json::from_str::<Value>(&ours).unwrap(), wire);
        }
    }

    #[test]
    fn other_version_file_controls_are_recognised_so_they_are_ignored_quietly() {
        let other = u64::from(PROTOCOL_VERSION) + 1;
        let cancel = |protocol: u64| {
            format!(r#"{{"type":"file-batch-cancel","protocol":{protocol},"batchId":"x"}}"#)
        };
        assert!(is_other_version_file_control(&cancel(other)));
        assert!(!is_other_version_file_control(&cancel(u64::from(
            PROTOCOL_VERSION
        ))));
        assert!(!is_other_version_file_control(
            r#"{"type":"nonsense","protocol":99}"#
        ));
        assert!(!is_other_version_file_control("not json"));
    }

    #[test]
    fn fixture_signaling_offers_parse() {
        let contract = fixture();
        for cases in [
            contract["signaling"]["fileOffer"].as_array().unwrap(),
            contract["signaling"]["fileOfferMore"]["cases"]
                .as_array()
                .unwrap(),
        ] {
            for case in cases {
                let text = case["text"].as_str().unwrap();
                assert_eq!(
                    valid_file_offer_text(text),
                    case["accepted"].as_bool().unwrap(),
                    "{text}"
                );
            }
        }
        let items = [FileOfferItem {
            id: 1,
            name: "report.pdf".into(),
            size: 1234,
            mime: "application/pdf".into(),
            mtime_ms: 1_700_000_000_000,
            sha256: "a".repeat(64),
        }];
        let built = file_offer_message(&test_id(7), &items, "clipboard");
        assert!(valid_file_offer_text(&built));
        assert_eq!(
            serde_json::from_str::<Value>(&built).unwrap(),
            serde_json::from_str::<Value>(
                contract["signaling"]["fileOffer"][0]["text"]
                    .as_str()
                    .unwrap()
            )
            .unwrap()
        );
    }

    /// Mirrors `valid_file_meta` in relay-rs/core/src/protocol.rs.
    fn valid_file_offer_text(text: &str) -> bool {
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return false;
        };
        let Some(items) = value["items"].as_array() else {
            return false;
        };
        let valid_items = items.iter().all(|item| {
            item["id"].as_u64().is_some_and(|id| id <= u32::MAX as u64)
                && item["name"]
                    .as_str()
                    .is_some_and(|name| !name.is_empty() && name.len() <= MAX_NAME_BYTES)
                && item["size"]
                    .as_u64()
                    .is_some_and(|size| size <= MAX_FILE_BYTES)
                && item["mime"]
                    .as_str()
                    .is_some_and(|mime| mime.len() <= MAX_MIME_BYTES)
                && item["mtimeMs"].as_u64().is_some()
                && item["sha256"].as_str().is_some_and(|hash| {
                    hash.len() == SHA256_BYTES * 2
                        && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                })
        });
        value["protocol"] == 3
            && value["offerId"].as_str().is_some_and(valid_id128)
            && valid_items
            && match value["type"].as_str() {
                Some("file-offer") => {
                    matches!(value["source"].as_str(), Some("clipboard" | "sendto"))
                }
                Some("file-offer-more") => {
                    value["from"].as_u64().is_some_and(|from| from >= 1) && !items.is_empty()
                }
                _ => false,
            }
    }
}
