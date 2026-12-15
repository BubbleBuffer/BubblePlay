//! File transfer v3, the viewer's side of the wire: the binary framing of the on-demand file
//! socket (`/file-ws`), its JSON payloads and the sealed control messages (`file-offer`,
//! `file-batch`, `file-batch-ack`, `file-request`). The same shapes as `file-client.js`, the
//! host's `file_transfer.rs` and `fixtures/file-transfer-contract.json`.
//!
//! Header (16 bytes): "BPF1", type u8, flags u8 (0), reserved u16 (0), transferId u32 LE,
//! seq u32 LE (DATA only, 0 otherwise).

use serde_json::{json, Value};

use super::dest::{Dest, DropPoint};

/// `protocol` of the sealed file messages and the `fileTransfer` capability a host must have.
pub(crate) const PROTOCOL: u64 = 3;
pub(crate) const HEADER: usize = 16;
const MAGIC: &[u8; 4] = b"BPF1";

pub(crate) const OFFER: u8 = 1;
pub(crate) const ACCEPT: u8 = 2;
pub(crate) const DATA: u8 = 3;
pub(crate) const ACK: u8 = 4;
pub(crate) const DONE: u8 = 5;
pub(crate) const CANCEL: u8 = 6;
pub(crate) const RESULT: u8 = 7;
pub(crate) const REQUEST: u8 = 8;

pub(crate) const MAX_CHUNK: usize = 65_536;
/// The sender keeps at most this much un-ACKed.
pub(crate) const WINDOW: u64 = 1 << 20;
/// The receiver ACKs at least every this many bytes, or every [`ACK_MS`] while data arrives.
pub(crate) const ACK_BYTES: u64 = 256 * 1024;
pub(crate) const ACK_MS: u64 = 100;
pub(crate) const MAX_FILE: u64 = 2 << 30;
pub(crate) const MAX_BATCH: usize = 64;
const MAX_JSON: usize = 4096;
const MAX_MESSAGE: usize = HEADER + MAX_CHUNK;
const MAX_NAME_BYTES: usize = 1024;
const MAX_MIME_BYTES: usize = 255;
const MAX_REASON_BYTES: usize = 256;

pub(crate) const PURPOSE_SAVE: &str = "save";
const PURPOSE_PASTE: &str = "paste";

/// One parsed packet of the file socket.
#[derive(Debug)]
pub(crate) struct Packet {
    pub kind: u8,
    pub transfer_id: u32,
    pub seq: u32,
    pub payload: Vec<u8>,
}

pub(crate) fn encode(kind: u8, transfer_id: u32, seq: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&[kind, 0, 0, 0]);
    out.extend_from_slice(&transfer_id.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

pub(crate) fn encode_json(kind: u8, transfer_id: u32, value: &Value) -> Vec<u8> {
    encode(kind, transfer_id, 0, value.to_string().as_bytes())
}

pub(crate) fn ack(transfer_id: u32, total: u64) -> Vec<u8> {
    encode(ACK, transfer_id, 0, &total.to_le_bytes())
}

/// A packet, or why it was rejected.
pub(crate) fn parse(bytes: &[u8]) -> Result<Packet, &'static str> {
    if bytes.len() < HEADER {
        return Err("short");
    }
    if bytes.len() > MAX_MESSAGE {
        return Err("too-large");
    }
    if &bytes[..4] != MAGIC {
        return Err("magic");
    }
    let kind = bytes[4];
    if !(OFFER..=REQUEST).contains(&kind) {
        return Err("type");
    }
    if bytes[5] != 0 || bytes[6..8] != [0, 0] {
        return Err("flags");
    }
    let transfer_id = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let seq = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let payload = bytes[HEADER..].to_vec();
    if kind != DATA && seq != 0 {
        return Err("seq");
    }
    payload_shape(kind, &payload)?;
    Ok(Packet {
        kind,
        transfer_id,
        seq,
        payload,
    })
}

fn payload_shape(kind: u8, payload: &[u8]) -> Result<(), &'static str> {
    let ok = match kind {
        ACCEPT => payload.is_empty(),
        DATA => !payload.is_empty(),
        ACK => payload.len() == 8,
        DONE => payload.len() == 32,
        _ if payload.is_empty() || payload.len() > MAX_JSON => false,
        OFFER => parse_meta(payload).is_some(),
        CANCEL => parse_cancel(payload).is_some(),
        RESULT => parse_result(payload).is_some(),
        _ => parse_request(payload).is_some(),
    };
    if ok {
        Ok(())
    } else {
        Err("payload")
    }
}

/// The ACK's running total (u64).
pub(crate) fn ack_total(packet: &Packet) -> u64 {
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&packet.payload[..8]);
    u64::from_le_bytes(raw)
}

/// An integral JSON number (no strings, no fractions), or none.
fn integer(value: &Value) -> Option<u64> {
    if let Some(n) = value.as_u64() {
        return Some(n);
    }
    let f = value.as_f64()?;
    (f >= 0.0 && f.fract() == 0.0 && f <= 9.007_199_254_740_991e15).then_some(f as u64)
}

fn field_text(value: &Value, key: &str, max_bytes: usize) -> Option<String> {
    let text = value.get(key)?.as_str()?;
    (text.len() <= max_bytes).then(|| text.to_owned())
}

fn name_field(value: &Value) -> Option<String> {
    field_text(value, "name", MAX_NAME_BYTES).filter(|name| !name.is_empty())
}

fn json_object(payload: &[u8]) -> Option<Value> {
    let value: Value = serde_json::from_slice(payload).ok()?;
    value.is_object().then_some(value)
}

/// 32 lowercase hex digits (128 random bits).
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

// ---- OFFER ------------------------------------------------------------------------------

/// The OFFER that starts a transfer (either direction).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Meta {
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub mtime_ms: u64,
    pub purpose: String,
    pub batch_id: String,
    pub batch_index: u64,
    pub batch_count: u64,
    /// Only a drop has one: where on the PC's screen the files land.
    pub drop: Option<DropPoint>,
}

impl Meta {
    pub(crate) fn to_json(&self) -> Value {
        let mut meta = json!({
            "name": self.name, "size": self.size, "mime": self.mime, "mtimeMs": self.mtime_ms,
            "purpose": self.purpose, "batchId": self.batch_id, "batchIndex": self.batch_index,
            "batchCount": self.batch_count,
        });
        if let Some(point) = self.drop {
            meta["drop"] = drop_json(point);
        }
        meta
    }
}

fn drop_json(point: DropPoint) -> Value {
    json!({
        "x": point.x, "y": point.y, "generation": point.generation,
        "viewportRevision": point.viewport_revision,
    })
}

pub(crate) fn parse_meta(payload: &[u8]) -> Option<Meta> {
    let value = json_object(payload)?;
    let size = integer(value.get("size")?).filter(|size| *size <= MAX_FILE)?;
    let purpose = field_text(&value, "purpose", 16)
        .filter(|purpose| purpose == PURPOSE_SAVE || purpose == PURPOSE_PASTE)?;
    let batch_id = field_text(&value, "batchId", 32).filter(|id| valid_id(id))?;
    let count = integer(value.get("batchCount")?).filter(|n| (1..=MAX_BATCH as u64).contains(n))?;
    let index = integer(value.get("batchIndex")?).filter(|index| *index < count)?;
    Some(Meta {
        name: name_field(&value)?,
        size,
        mime: field_text(&value, "mime", MAX_MIME_BYTES)?,
        mtime_ms: integer(value.get("mtimeMs")?)?,
        purpose,
        batch_id,
        batch_index: index,
        batch_count: count,
        drop: None,
    })
}

// ---- REQUEST / CANCEL / RESULT ------------------------------------------------------------

pub(crate) fn request_json(offer_id: &str, id: u32) -> Value {
    json!({ "offerId": offer_id, "id": id })
}

fn parse_request(payload: &[u8]) -> Option<(String, u32)> {
    let value = json_object(payload)?;
    let offer_id = field_text(&value, "offerId", 32).filter(|id| valid_id(id))?;
    let id = u32::try_from(integer(value.get("id")?)?).ok()?;
    Some((offer_id, id))
}

pub(crate) fn cancel_json(reason: &str) -> Value {
    json!({ "reason": reason })
}

pub(crate) fn parse_cancel(payload: &[u8]) -> Option<String> {
    field_text(&json_object(payload)?, "reason", MAX_REASON_BYTES)
}

pub(crate) fn result_json(ok: bool, error: Option<&str>) -> Value {
    match error {
        Some(error) => json!({ "ok": ok, "error": error }),
        None => json!({ "ok": ok }),
    }
}

/// `(ok, error)`, or none when malformed.
pub(crate) fn parse_result(payload: &[u8]) -> Option<(bool, Option<String>)> {
    let value = json_object(payload)?;
    let ok = value.get("ok")?.as_bool()?;
    let error = match value.get("error") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text.len() <= MAX_REASON_BYTES => Some(text.clone()),
        Some(_) => return None,
    };
    Some((ok, error))
}

// ---- signaling: file-offer ----------------------------------------------------------------

/// One offered file; `sha256` (64 lowercase hex digits) is sealed with the offer: a download is
/// verified against it, never against the file socket.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Item {
    pub id: u32,
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// A host offer; empty `items` withdraws the previous one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Offer {
    pub offer_id: String,
    pub items: Vec<Item>,
}

impl Offer {
    pub(crate) fn total_bytes(&self) -> u64 {
        self.items.iter().map(|item| item.size).sum()
    }
}

pub(crate) fn parse_offer(msg: &Value) -> Option<Offer> {
    if integer(msg.get("protocol")?)? != PROTOCOL {
        return None;
    }
    let offer_id = field_text(msg, "offerId", 32).filter(|id| valid_id(id))?;
    field_text(msg, "source", 16).filter(|source| source == "clipboard" || source == "sendto")?;
    let array = msg.get("items")?.as_array()?;
    if array.len() > MAX_BATCH {
        return None;
    }
    let mut items: Vec<Item> = Vec::with_capacity(array.len());
    for entry in array {
        let item = parse_item(entry)?;
        if items.iter().any(|other| other.id == item.id) {
            return None;
        }
        items.push(item);
    }
    Some(Offer { offer_id, items })
}

fn parse_item(entry: &Value) -> Option<Item> {
    let sha256 = field_text(entry, "sha256", 64).filter(|hash| {
        hash.len() == 64
            && hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })?;
    field_text(entry, "mime", MAX_MIME_BYTES)?;
    integer(entry.get("mtimeMs")?)?;
    Some(Item {
        id: u32::try_from(integer(entry.get("id")?)?).ok()?,
        name: name_field(entry)?,
        size: integer(entry.get("size")?).filter(|size| *size <= MAX_FILE)?,
        sha256,
    })
}

// ---- sealed control: file-batch / file-batch-ack / file-request ----------------------------

/// One file of a `file-batch` announcement: the PC accepts exactly these bytes for it.
#[derive(Debug, Clone)]
pub(crate) struct Announced {
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub mtime_ms: u64,
    pub sha256: [u8; 32],
}

pub(crate) fn batch_message(batch_id: &str, dest: Dest, files: &[Announced]) -> String {
    let files: Vec<Value> = files
        .iter()
        .map(|file| {
            json!({
                "name": file.name, "size": file.size, "mime": file.mime,
                "mtimeMs": file.mtime_ms, "sha256": hex(&file.sha256),
            })
        })
        .collect();
    let mut message = json!({
        "type": "file-batch", "protocol": PROTOCOL, "batchId": batch_id, "purpose": dest.purpose(),
        "files": files,
    });
    if let Some(point) = dest.point() {
        message["drop"] = drop_json(point);
    }
    message.to_string()
}

pub(crate) fn batch_cancel_message(batch_id: &str) -> String {
    json!({ "type": "file-batch-cancel", "protocol": PROTOCOL, "batchId": batch_id }).to_string()
}

pub(crate) fn request_message(offer_id: &str, ids: &[u32]) -> String {
    json!({ "type": "file-request", "protocol": PROTOCOL, "offerId": offer_id, "ids": ids })
        .to_string()
}

/// Whether the file socket's OFFER agrees with the sealed offer item: only the size has to
/// match, the saved name and size come from the sealed offer.
pub(crate) fn matches_offer(item: &Item, offer_id: &str, meta: &Meta) -> bool {
    meta.batch_id == offer_id && meta.size == item.size
}

/// The PC's `file-batch-ack`; `error` is set when the batch was refused.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BatchAck {
    pub batch_id: String,
    pub ok: bool,
    pub error: Option<String>,
}

pub(crate) fn parse_batch_ack(msg: &Value) -> Option<BatchAck> {
    if integer(msg.get("protocol")?)? != PROTOCOL {
        return None;
    }
    Some(BatchAck {
        batch_id: field_text(msg, "batchId", 32).filter(|id| valid_id(id))?,
        ok: msg.get("ok")?.as_bool()?,
        error: field_text(msg, "error", MAX_REASON_BYTES),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> Meta {
        Meta {
            name: "a.txt".into(),
            size: 3,
            mime: "text/plain".into(),
            mtime_ms: 5,
            purpose: PURPOSE_SAVE.into(),
            batch_id: "0123456789abcdef0123456789abcdef".into(),
            batch_index: 0,
            batch_count: 1,
            drop: None,
        }
    }

    /// A drop is announced and offered with the same purpose and spot, as the host demands; a
    /// save or a paste has no spot.
    #[test]
    fn a_drop_carries_its_spot_in_the_batch_and_every_offer() {
        let point = DropPoint { x: 100, y: 200, generation: 3, viewport_revision: 0 };
        let file = Announced {
            name: "a.txt".into(),
            size: 3,
            mime: String::new(),
            mtime_ms: 5,
            sha256: [0; 32],
        };
        let batch = |dest| {
            let text = batch_message("id", dest, std::slice::from_ref(&file));
            serde_json::from_str::<Value>(&text).unwrap()
        };
        let spot = json!({"x": 100, "y": 200, "generation": 3, "viewportRevision": 0});
        let dropped = batch(Dest::Drop(point));
        assert_eq!((&dropped["purpose"], &dropped["drop"]), (&json!("drop"), &spot));
        for dest in [Dest::Save, Dest::Paste] {
            assert!(batch(dest).get("drop").is_none());
            assert_eq!(batch(dest)["purpose"], dest.purpose());
        }
        let offer = Meta { purpose: "drop".into(), drop: Some(point), ..meta() };
        assert_eq!(offer.to_json()["drop"], spot);
        assert!(meta().to_json().get("drop").is_none());
    }

    /// The framing and the payload checks the host also enforces (a malformed packet from the
    /// PC is dropped, never acted on).
    #[test]
    fn packets_round_trip_and_bad_ones_are_rejected() {
        let offer = encode_json(OFFER, 7, &meta().to_json());
        let packet = parse(&offer).unwrap();
        assert_eq!((packet.kind, packet.transfer_id, packet.seq), (OFFER, 7, 0));
        assert_eq!(parse_meta(&packet.payload), Some(meta()));
        let data = encode(DATA, 7, 9, b"xyz");
        assert_eq!(parse(&data).unwrap().seq, 9);
        assert_eq!(ack_total(&parse(&ack(7, 1 << 33)).unwrap()), 1 << 33);
        let mut bad_magic = data.clone();
        bad_magic[0] = b'X';
        let mut bad_flags = data.clone();
        bad_flags[5] = 1;
        let cases: [(Vec<u8>, &str); 7] = [
            (vec![0; 4], "short"),
            (bad_magic, "magic"),
            (bad_flags, "flags"),
            (encode(9, 1, 0, b"{}"), "type"),
            (encode(ACK, 1, 4, &[0; 8]), "seq"),
            (encode(DONE, 1, 0, &[0; 31]), "payload"),
            (encode(DATA, 1, 0, &[]), "payload"),
        ];
        for (bytes, why) in cases {
            assert_eq!(parse(&bytes).unwrap_err(), why);
        }
        assert!(parse(&encode(OFFER, 1, 0, br#"{"name":"x"}"#)).is_err());
    }

    /// The sealed `file-offer` is only believed with the right protocol, a hex id and sane items.
    #[test]
    fn offers_are_checked() {
        let id = "0123456789abcdef0123456789abcdef";
        let item = json!({"id": 0, "name": "a.txt", "size": 3, "mime": "text/plain", "mtimeMs": 1,
            "sha256": "0".repeat(64)});
        let good = json!({"type": "file-offer", "protocol": 3, "offerId": id, "source": "sendto",
            "items": [item]});
        let offer = parse_offer(&good).unwrap();
        assert_eq!((offer.items.len(), offer.total_bytes()), (1, 3));
        let mut withdrawn = good.clone();
        withdrawn["items"] = json!([]);
        assert!(parse_offer(&withdrawn).unwrap().items.is_empty());
        for (key, value) in [
            ("protocol", json!(2)),
            ("offerId", json!("ABC")),
            ("source", json!("web")),
            ("items", json!([item, item])),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            assert!(parse_offer(&bad).is_none(), "{key}");
        }
    }
}
