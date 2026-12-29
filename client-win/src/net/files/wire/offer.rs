//! What the PC offers for download: the sealed `file-offer` and the `file-offer-more` messages
//! with the rest of a long one.

use std::collections::HashSet;

use serde_json::Value;

use super::{field_text, integer, name_field, valid_id, MAX_FILE, MAX_MIME_BYTES, PROTOCOL};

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
    (integer(msg.get("protocol")?)? == PROTOCOL).then_some(())?;
    let offer_id = field_text(msg, "offerId", 32).filter(|id| valid_id(id))?;
    field_text(msg, "source", 16).filter(|source| source == "clipboard" || source == "sendto")?;
    let items = parse_items(msg.get("items")?.as_array()?)?;
    Some(Offer { offer_id, items })
}

fn parse_items(array: &[Value]) -> Option<Vec<Item>> {
    let items: Vec<Item> = array.iter().map(parse_item).collect::<Option<_>>()?;
    let ids: HashSet<u32> = items.iter().map(|item| item.id).collect();
    (ids.len() == items.len()).then_some(items)
}

/// Further items appended to the current offer.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OfferMore {
    pub offer_id: String,
    pub from: usize,
    pub items: Vec<Item>,
}

pub(crate) fn parse_offer_more(msg: &Value) -> Option<OfferMore> {
    (integer(msg.get("protocol")?)? == PROTOCOL).then_some(())?;
    let offer_id = field_text(msg, "offerId", 32).filter(|id| valid_id(id))?;
    let from = usize::try_from(integer(msg.get("from")?)?).ok()?;
    let items = parse_items(msg.get("items")?.as_array()?)?;
    (from > 0 && !items.is_empty()).then_some(OfferMore {
        offer_id,
        from,
        items,
    })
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
