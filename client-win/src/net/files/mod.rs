//! File transfer between this computer and the PC, both directions, as the web viewer does it
//! (`file-client.js`, `file-ui.js`): the sealed `file-offer`, `file-batch`, `file-batch-ack`
//! and `file-request` messages on the `/ws` control channel, and the binary transfers on an
//! on-demand `/file-ws` socket.
//!
//! The hub is what the rest of the client talks to: nonblocking calls from the session thread
//! and the UI. The engine (its own thread and runtime) owns the socket and the files.

mod batch;
mod download;
mod engine;
mod hash;
mod names;
mod state;
mod upload;
mod wire;

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use crate::model::files::{FileAction, FileDirection, FileOffer, FilesState};

use super::config::RelayEndpoint;
use state::{Shared, Wake};

const NOT_READY_STATUS: &str = "Files are available once remote input is ready.";
const SECURE_STATUS: &str = "Files are paused on the Windows secure desktop.";

/// Where the file socket connects: the relay, the PC and the `/ws` epoch's media ticket.
#[derive(Clone)]
pub(crate) struct Grant {
    pub endpoint: RelayEndpoint,
    /// `pc=<id>&epoch=<wire>` (or just the epoch without a chosen PC).
    pub query: String,
    pub ticket: String,
}

/// What the session thread knows about the current `/ws` epoch.
pub(crate) struct Link<'a> {
    pub relay: &'a str,
    pub pc: Option<String>,
    pub wire_epoch: &'a str,
    pub ticket: &'a str,
    /// Remote input is ready.
    pub ready: bool,
}

/// A file picked for upload, already looked at on the UI thread.
pub(crate) struct Seed {
    pub row: u64,
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub mtime_ms: u64,
}

pub(crate) enum Cmd {
    Bind(Option<Grant>),
    Upload(Vec<Seed>),
    Prepared(upload::Prepared),
    Download {
        offer_id: String,
        items: Vec<(u64, wire::Item)>,
    },
    Cancel(u64),
    BatchAck(wire::BatchAck),
}

#[derive(Clone, Default)]
pub struct FileHub {
    shared: Shared,
    engine: Arc<Mutex<Option<UnboundedSender<Cmd>>>>,
}

impl fmt::Debug for FileHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileHub")
    }
}

impl FileHub {
    pub(crate) fn set_wake(&self, wake: Wake) {
        self.shared.set_wake(wake);
    }

    /// `host-capabilities.fileTransfer`: the host takes files from protocol 3 on.
    pub(crate) fn set_capable(&self, value: &Value) {
        let capable = value
            .as_u64()
            .is_some_and(|version| version >= wire::PROTOCOL);
        self.shared.lock().capable = capable;
        self.shared.wake();
    }

    /// The sealed `file-offer`; no items withdraws the previous offer.
    pub(crate) fn on_offer(&self, message: &Value) {
        let Some(offer) = wire::parse_offer(message) else {
            return;
        };
        {
            let mut state = self.shared.lock();
            let new_id = state.offer.as_ref().map(|old| old.offer_id.as_str())
                != Some(offer.offer_id.as_str());
            if offer.items.is_empty() {
                state.offer = None;
            } else {
                if new_id {
                    state.offer_hidden = false;
                }
                state.offer = Some(offer);
            }
        }
        self.shared.wake();
    }

    pub(crate) fn on_batch_ack(&self, message: &Value) {
        if let Some(ack) = wire::parse_batch_ack(message) {
            self.send(Cmd::BatchAck(ack));
        }
    }

    /// Called every turn of the session loop: the file socket follows the current `/ws` epoch.
    pub(crate) fn sync(&self, link: Link<'_>) {
        let Link {
            relay,
            pc,
            wire_epoch,
            ticket,
            ready,
        } = link;
        {
            let mut state = self.shared.lock();
            let changed = state.ready != ready;
            state.ready = ready;
            // The engine thread only starts once the host has said it takes files.
            if !state.capable || state.bound.as_deref() == Some(wire_epoch) {
                drop(state);
                if changed {
                    self.shared.wake();
                }
                return;
            }
            state.bound = Some(wire_epoch.to_owned());
        }
        let grant = RelayEndpoint::parse(relay).ok().map(|endpoint| Grant {
            endpoint,
            query: match pc {
                Some(pc) => format!("pc={pc}&epoch={wire_epoch}"),
                None => format!("epoch={wire_epoch}"),
            },
            ticket: ticket.to_owned(),
        });
        self.send(Cmd::Bind(grant));
    }

    /// The sealed control messages queued by the engine, for the session thread to send.
    pub(crate) fn take_outbound(&self) -> Vec<String> {
        self.shared.take_outbound()
    }

    /// The Files panel's state; `secure` is the Windows secure desktop.
    pub(crate) fn view(&self, secure: bool) -> FilesState {
        let rows = self.shared.rows();
        let state = self.shared.lock();
        let available = state.capable && state.ready && !secure;
        let status = match (state.capable, available, secure) {
            (true, false, true) => Some(SECURE_STATUS.to_owned()),
            (true, false, false) => Some(NOT_READY_STATUS.to_owned()),
            _ => None,
        };
        let offer = state
            .offer
            .as_ref()
            .filter(|_| !state.offer_hidden)
            .map(|offer| FileOffer {
                count: offer.items.len() as u32,
                bytes: offer.total_bytes(),
            });
        FilesState {
            capable: state.capable,
            available,
            status,
            offer,
            rows,
        }
    }

    pub(crate) fn act(&self, action: FileAction) {
        match action {
            FileAction::Send { paths } => self.send_files(paths),
            FileAction::Download => self.download(),
            FileAction::DismissOffer => {
                self.shared.lock().offer_hidden = true;
                self.shared.wake();
            }
            FileAction::Cancel { id } => self.send(Cmd::Cancel(id)),
            FileAction::Dismiss { id } => self.shared.dismiss(id),
        }
    }

    /// One row per picked file. A file that cannot be sent fails its own row; the rest go as one
    /// batch.
    fn send_files(&self, paths: Vec<String>) {
        let mut seeds = Vec::new();
        for path in paths {
            let path = PathBuf::from(path);
            let name = upload::upload_name(&path);
            let meta = std::fs::metadata(&path).ok().filter(|meta| meta.is_file());
            let row = self.shared.add_row(
                FileDirection::Up,
                name.clone(),
                meta.as_ref().map_or(0, |m| m.len()),
            );
            match meta {
                None => self.shared.fail(row, "unreadable"),
                Some(_) if seeds.len() >= wire::MAX_BATCH => self.shared.fail(row, "too-many"),
                Some(meta) if meta.len() > wire::MAX_FILE => self.shared.fail(row, "too-large"),
                Some(meta) => seeds.push(Seed {
                    row,
                    path,
                    name,
                    size: meta.len(),
                    mtime_ms: upload::modified_ms(&meta),
                }),
            }
        }
        if !seeds.is_empty() {
            self.send(Cmd::Upload(seeds));
        }
    }

    fn download(&self) {
        let offer = {
            let mut state = self.shared.lock();
            if !state.capable {
                return;
            }
            state.offer_hidden = true;
            state.offer.clone()
        };
        let Some(offer) = offer else { return };
        let items = offer
            .items
            .into_iter()
            .map(|item| {
                let name = names::sanitize_file_name(&item.name);
                (
                    self.shared.add_row(FileDirection::Down, name, item.size),
                    item,
                )
            })
            .collect();
        self.send(Cmd::Download {
            offer_id: offer.offer_id,
            items,
        });
    }

    /// Hand a command to the engine, starting its thread on first use.
    fn send(&self, command: Cmd) {
        let mut engine = self.engine.lock().unwrap_or_else(|p| p.into_inner());
        if engine.is_none() {
            let (tx, rx) = unbounded_channel();
            engine::spawn(self.shared.clone(), tx.clone(), rx);
            *engine = Some(tx);
        }
        if let Some(tx) = engine.as_ref() {
            if tx.send(command).is_err() {
                // The engine thread is gone (it failed to start): its rows can never finish.
                *engine = None;
                self.fail_waiting();
            }
        }
    }

    fn fail_waiting(&self) {
        for row in self.shared.rows() {
            if !row.state.finished() {
                self.shared.fail(row.id, "no-peer");
            }
        }
    }
}
