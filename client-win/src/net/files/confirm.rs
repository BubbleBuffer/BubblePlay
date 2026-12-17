//! The sealed `file-result` (docs/architecture/relay-e2ee.md, "File chunks"). In a sealed session
//! the receiver of a transfer says over the sealed control channel how it ended. An upload counts
//! as delivered only on the PC's sealed `ok`: the clear RESULT `ok` on the file socket is a hint.
//! With no sealed result 30 seconds after the hint (or after the socket closed following DONE) the
//! row ends as [`NOT_CONFIRMED`]. A download this app received tells the PC the same way, before
//! its clear RESULT.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::download::DownJob;
use super::engine::Engine;
use super::upload::ActiveUp;
use super::state::Shared;
use super::wire;

/// The error code of a transfer no sealed result confirmed; the panel words it "Not confirmed"
/// (`describeFileError`), as the web viewer and Android do.
pub(super) const NOT_CONFIRMED: &str = "not-confirmed";
/// How long a sealed result is awaited after the clear RESULT `ok`.
pub(super) const WAIT: Duration = Duration::from_secs(30);
/// Sealed results kept for uploads whose clear RESULT has not come yet.
const KEPT: usize = 64;

/// The pair the file stream key uses: batch id and batch index.
pub(super) type Key = (String, u32);

/// The receiver's verdict: `Err` is its RESULT error code.
pub(super) type Verdict = Result<(), String>;

/// A parsed sealed `file-result`.
#[derive(Debug, PartialEq)]
pub(crate) struct FileResult {
    pub(super) key: Key,
    pub(super) verdict: Verdict,
}

pub(crate) fn parse_file_result(msg: &Value) -> Option<FileResult> {
    let object = msg.as_object()?;
    let only = ["type", "protocol", "batchId", "index", "ok", "error"];
    if object.keys().any(|key| !only.contains(&key.as_str()))
        || object.get("protocol")?.as_u64()? != wire::PROTOCOL
    {
        return None;
    }
    let id = object.get("batchId")?.as_str()?;
    let index = u32::try_from(object.get("index")?.as_u64()?).ok()?;
    let error = match object.get("error") {
        None => None,
        Some(Value::String(code)) if (1..=32).contains(&code.len()) => Some(code.clone()),
        Some(_) => return None,
    };
    let verdict = match (object.get("ok")?.as_bool()?, error) {
        (true, None) => Ok(()),
        (false, error) => Err(error.unwrap_or_else(|| "unexpected".to_owned())),
        (true, Some(_)) => return None,
    };
    wire::valid_id(id).then(|| FileResult {
        key: (id.to_owned(), index),
        verdict,
    })
}

/// The sealed `file-result` this app sends for a download it received: `error` is `None` when
/// the file passed its final check.
pub(super) fn file_result_message(offer: &str, item: u32, error: Option<&str>) -> String {
    let mut message = json!({
        "type": "file-result", "protocol": wire::PROTOCOL, "batchId": offer, "index": item,
        "ok": error.is_none(),
    });
    if let Some(error) = error {
        message["error"] = error.into();
    }
    message.to_string()
}

/// An upload past its clear RESULT `ok` (or the close after DONE) that waits for its sealed one.
pub(super) struct Waiting {
    pub(super) key: Key,
    pub(super) row: u64,
    pub(super) since: Instant,
}

#[derive(Default)]
pub(crate) struct Confirm {
    /// Sealed results that arrived before the clear RESULT.
    arrived: HashMap<Key, Verdict>,
    waiting: Vec<Waiting>,
}

impl Confirm {
    /// The clear RESULT `ok` came: the verdict if it is already here, otherwise it waits.
    fn wait(&mut self, waiting: Waiting) -> Option<(Waiting, Verdict)> {
        match self.arrived.remove(&waiting.key) {
            Some(verdict) => Some((waiting, verdict)),
            None => {
                self.waiting.push(waiting);
                None
            }
        }
    }

    /// A sealed result: it ends the upload waiting for it. One for an upload still under way is
    /// kept for its clear RESULT; an unmatched or duplicate one is ignored.
    fn arrive(&mut self, key: Key, verdict: Verdict, active: bool) -> Option<(Waiting, Verdict)> {
        if let Some(at) = self.waiting.iter().position(|waiting| waiting.key == key) {
            return Some((self.waiting.remove(at), verdict));
        }
        if active && self.arrived.len() < KEPT {
            self.arrived.entry(key).or_insert(verdict);
        }
        None
    }

    fn expired(&mut self, now: Instant) -> Vec<Waiting> {
        let (late, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|waiting| now.saturating_duration_since(waiting.since) >= WAIT);
        self.waiting = keep;
        late
    }
}

impl Engine {
    /// A sealed upload got its clear RESULT `ok` (or lost the socket after DONE): it ends on the
    /// sealed verdict, here already or within [`WAIT`].
    pub(super) fn await_confirmation(&mut self, row: u64, key: Key, now: Instant) {
        let waiting = Waiting { key, row, since: now };
        if let Some((waiting, verdict)) = self.confirm.wait(waiting) {
            self.settle(waiting, verdict);
        }
    }

    /// An upload's clear RESULT `ok` came, or its socket closed after DONE.
    pub(super) fn wait_for_result(&mut self, active: ActiveUp) {
        let key = (active.job.batch.clone(), active.job.index as u32);
        self.await_confirmation(active.job.row, key, Instant::now());
    }

    /// The PC's sealed `file-result`. Unsealed sessions take none.
    pub(super) fn on_file_result(&mut self, result: FileResult) {
        if self.seal.is_none() {
            return;
        }
        let FileResult { key, verdict } = result;
        let active = self.up_key_active(&key);
        if let Some((waiting, verdict)) = self.confirm.arrive(key, verdict, active) {
            self.settle(waiting, verdict);
        }
    }

    fn up_key_active(&self, key: &Key) -> bool {
        self.up
            .iter()
            .chain(&self.offered)
            .chain(&self.settling)
            .any(|active| active.job.batch == key.0 && active.job.index as u32 == key.1)
    }

    fn settle(&mut self, waiting: Waiting, verdict: Verdict) {
        let batch = waiting.key.0;
        match verdict {
            Ok(()) => {
                self.finish_row(waiting.row, true, None);
                self.finish_batch_item(&batch, true);
            }
            Err(code) => {
                self.save_instead(&batch, &code);
                self.finish_row(waiting.row, false, Some(&code));
                self.finish_batch_item(&batch, false);
            }
        }
    }

    /// Uploads whose 30 seconds are over end as not confirmed, logged `e2ee-result`.
    pub(super) fn confirm_timers(&mut self, now: Instant) {
        for waiting in self.confirm.expired(now) {
            self.shared.note("file e2ee-result: not confirmed".to_owned());
            self.finish_row(waiting.row, false, Some(NOT_CONFIRMED));
            self.finish_batch_item(&waiting.key.0, false);
        }
    }
}

/// Tells the PC, before the clear RESULT, how a sealed download ended here.
pub(super) fn tell_download_result(shared: &Shared, job: &DownJob, error: Option<&str>) {
    shared.push_outbound(file_result_message(&job.offer_id, job.item.id, error));
}

#[cfg(test)]
#[path = "confirm_tests.rs"]
mod tests;
