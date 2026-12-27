//! What the access popups show and the rules for how events change them. No Win32 here.
//!
//! One [`Prompt`] per device: a second request for the same ID refreshes it, it never stacks.
//! The host answers a timeout itself, so a prompt that runs out only closes. An answer is sent
//! once: after Allow or Deny the prompt is gone and a second click finds nothing.

use std::time::{Duration, SystemTime};

use super::text::one_line;
use crate::devices_ui_api::{DevicesCommand, DevicesEvent};

/// Text shown for a device that sent no name.
const UNNAMED: &str = "Unnamed device";

fn display_name(name: &str) -> &str {
    if name.trim().is_empty() {
        UNNAMED
    } else {
        name
    }
}

/// `4:32`, rounded up so the last second reads `0:01`, not `0:00`.
pub(super) fn format_countdown(remaining: Duration) -> String {
    let secs = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// What the owner can answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Allow,
    Deny,
}

/// The answer Enter gives and the button that takes the initial focus.
pub const DEFAULT_ANSWER: Answer = Answer::Deny;

/// What an event did to the set of popups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Opened(String),
    Refreshed(String),
    Closed(String),
}

/// One waiting device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub id: String,
    pub name: String,
    pub expires_at: SystemTime,
    /// Place on screen, from 0. The lowest free place is reused.
    pub slot: usize,
}

/// The open popups, oldest first.
#[derive(Default)]
pub struct Prompts {
    items: Vec<Prompt>,
}

impl Prompts {
    /// Applies a host event. Only the two access events matter here.
    pub fn apply(&mut self, event: DevicesEvent) -> Option<Change> {
        match event {
            DevicesEvent::AccessRequest {
                id,
                name,
                expires_at,
            } => {
                if let Some(prompt) = self.items.iter_mut().find(|prompt| prompt.id == id) {
                    prompt.name = name;
                    prompt.expires_at = expires_at;
                    return Some(Change::Refreshed(id));
                }
                let slot = (0..)
                    .find(|slot| self.items.iter().all(|prompt| prompt.slot != *slot))
                    .unwrap_or(0);
                self.items.push(Prompt {
                    id: id.clone(),
                    name,
                    expires_at,
                    slot,
                });
                Some(Change::Opened(id))
            }
            DevicesEvent::AccessEnded { id } => self.remove(&id).map(|_| Change::Closed(id)),
            _ => None,
        }
    }

    /// The owner's answer. `None` when this device has no open prompt, so nothing is sent twice.
    pub fn answer(&mut self, id: &str, answer: Answer) -> Option<DevicesCommand> {
        self.remove(id)?;
        Some(match answer {
            Answer::Allow => DevicesCommand::AccessAllow(id.to_owned()),
            Answer::Deny => DevicesCommand::AccessDeny(id.to_owned()),
        })
    }

    /// Closes the prompts whose time is up and returns their IDs. Nothing is sent: the host
    /// answers its own timeout.
    pub fn tick(&mut self, now: SystemTime) -> Vec<String> {
        let ended: Vec<String> = self
            .items
            .iter()
            .filter(|prompt| prompt.expires_at <= now)
            .map(|prompt| prompt.id.clone())
            .collect();
        self.items.retain(|prompt| prompt.expires_at > now);
        ended
    }

    pub fn get(&self, id: &str) -> Option<&Prompt> {
        self.items.iter().find(|prompt| prompt.id == id)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The device name as the popup shows it: one clean line, `Unnamed device` when empty.
    pub fn name_text(&self, id: &str) -> String {
        self.get(id)
            .map(|prompt| {
                let line = one_line(&prompt.name);
                display_name(&line).to_owned()
            })
            .unwrap_or_default()
    }

    /// The ID line, the same text the Devices list shows for this device, as one clean line.
    pub fn id_text(&self, id: &str) -> String {
        self.get(id)
            .map(|prompt| one_line(&prompt.id))
            .unwrap_or_default()
    }

    /// `Closes in 0:27`: the time left to answer.
    pub fn countdown_text(&self, id: &str, now: SystemTime) -> String {
        let remaining = self
            .get(id)
            .and_then(|prompt| prompt.expires_at.duration_since(now).ok())
            .unwrap_or(Duration::ZERO);
        format!("Closes in {}", format_countdown(remaining))
    }

    fn remove(&mut self, id: &str) -> Option<Prompt> {
        let at = self.items.iter().position(|prompt| prompt.id == id)?;
        Some(self.items.remove(at))
    }
}

/// How many popups fit in the work area `[left, top, right, bottom]` without covering each other.
pub fn popup_capacity(work: [i32; 4], size: (i32, i32), margin: i32, gap: i32) -> usize {
    let [left, top, right, bottom] = work;
    let rows = ((bottom - top - 2 * margin + gap) / (size.1 + gap)).max(1);
    let columns = ((right - left - 2 * margin + gap) / (size.0 + gap)).max(1);
    (rows * columns) as usize
}

/// Top-left of the popup in `slot`, in screen pixels. Popups stack upward from the bottom-right
/// corner of the work area `[left, top, right, bottom]`; when a column is full the next slot
/// starts a column to the left. Up to [`popup_capacity`] popups never overlap; beyond that the
/// next round starts again at the corner, shifted a little so the title bars stay visible.
pub fn popup_origin(
    work: [i32; 4],
    size: (i32, i32),
    slot: usize,
    margin: i32,
    gap: i32,
) -> (i32, i32) {
    let [left, top, right, bottom] = work;
    let (width, height) = size;
    let capacity = popup_capacity(work, size, margin, gap);
    let (round, slot) = ((slot / capacity) as i32, slot % capacity);
    let rows = ((bottom - top - 2 * margin + gap) / (height + gap)).max(1) as usize;
    let (column, row) = ((slot / rows) as i32, (slot % rows) as i32);
    let shift = round * 2 * margin;
    let x = (right - margin - width - column * (width + gap) - shift).max(left);
    let y = (bottom - margin - (row + 1) * height - row * gap - shift).max(top);
    (x, y)
}
