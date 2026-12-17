//! The transfer engine: one thread with its own runtime that owns the `/file-ws` socket and
//! the files being read and written. One upload and one download run at a time, the others
//! wait their turn. A socket that drops stops the running transfers (no resume); queued ones go
//! out on a new socket. The socket opens on demand and closes after 60 s without work.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::{interval, timeout, MissedTickBehavior};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::model::files::FileState;

use super::batch::Batch;
use super::download::{ActiveDown, DownJob};
use crate::net::media_e2e::FileSeal;

use super::state::Shared;
use super::upload::{ActiveUp, UpJob};
use super::{wire, Cmd, Grant};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type Item = Option<Result<Message, tungstenite::Error>>;

const OPEN_WAIT: Duration = Duration::from_secs(10);
const PEER_WAIT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(15);
const IDLE_CLOSE: Duration = Duration::from_secs(60);
/// A transfer that waits on the PC hears nothing at all for this long: it has stalled.
const HOST_SILENCE: Duration = Duration::from_secs(30);
/// Files sent and waiting for the PC to finish the drop may be quiet longer (it unpacks them).
const SETTLE_SILENCE: Duration = Duration::from_secs(120);
const OPEN_TRIES: u32 = 3;

/// An open `/file-ws` socket.
pub(super) struct Conn {
    pub(super) sink: SplitSink<Socket, Message>,
    source: SplitStream<Socket>,
    /// The relay said the PC's file socket is there (`file-peer`).
    pub(super) peer: bool,
    peer_deadline: Instant,
    next_ping: Instant,
    idle_since: Instant,
    /// When anything last came in on this socket.
    last_rx: Instant,
}

pub(super) struct Engine {
    pub(super) shared: Shared,
    pub(super) tx: UnboundedSender<Cmd>,
    pub(super) grant: Option<Grant>,
    /// The sealing state of the bound handshake; transfers started under it are sealed.
    pub(super) seal: Option<FileSeal>,
    pub(super) conn: Option<Conn>,
    pub(super) ups: VecDeque<UpJob>,
    pub(super) downs: VecDeque<DownJob>,
    pub(super) up: Option<ActiveUp>,
    /// A drop batch offers every file before any data goes out: these are offered, not started.
    pub(super) offered: VecDeque<ActiveUp>,
    /// Files of a drop batch whose DONE is sent; the PC answers all of them when the drop ends.
    pub(super) settling: Vec<ActiveUp>,
    /// ACCEPTs still awaited before the running upload (or the drop batch) may send data.
    pub(super) accepts_due: usize,
    pub(super) down: Option<ActiveDown>,
    pub(super) batches: HashMap<String, Batch>,
    /// Uploads that wait for the PC's sealed result.
    pub(super) confirm: super::confirm::Confirm,
    next_tid: u32,
    failures: u32,
    reconnect_at: Option<Instant>,
}

/// Start the engine thread. When it cannot start, the channel closes and the hub notices.
pub(super) fn spawn(shared: Shared, tx: UnboundedSender<Cmd>, rx: UnboundedReceiver<Cmd>) {
    let started = std::thread::Builder::new()
        .name("bp-files".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(Engine::new(shared, tx).run(rx));
        });
    drop(started);
}

async fn next_message(conn: &mut Option<Conn>) -> Item {
    match conn {
        Some(conn) => conn.source.next().await,
        None => std::future::pending().await,
    }
}

async fn connect(
    url: &str,
    ticket: &str,
) -> Option<(SplitSink<Socket, Message>, SplitStream<Socket>)> {
    let request = url.into_client_request().ok()?;
    let (socket, _) = crate::net::tls::connect(request).await.ok()?;
    let (mut sink, source) = socket.split();
    let hello = json!({"type": "hello", "role": "file-viewer", "ticket": ticket}).to_string();
    sink.send(Message::Text(hello.into())).await.ok()?;
    Some((sink, source))
}

impl Engine {
    pub(super) fn new(shared: Shared, tx: UnboundedSender<Cmd>) -> Self {
        Self {
            shared,
            tx,
            grant: None,
            seal: None,
            conn: None,
            ups: VecDeque::new(),
            downs: VecDeque::new(),
            up: None,
            offered: VecDeque::new(),
            settling: Vec::new(),
            accepts_due: 0,
            down: None,
            batches: HashMap::new(),
            confirm: Default::default(),
            next_tid: 1,
            failures: 0,
            reconnect_at: None,
        }
    }

    async fn run(mut self, mut rx: UnboundedReceiver<Cmd>) {
        let mut tick = interval(Duration::from_millis(100));
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                command = rx.recv() => match command {
                    Some(command) => self.command(command).await,
                    None => break,
                },
                item = next_message(&mut self.conn) => self.on_message(item).await,
                _ = tick.tick() => self.on_tick().await,
            }
        }
        self.conn = None;
    }

    async fn command(&mut self, command: Cmd) {
        match command {
            Cmd::Bind(grant) => self.bind(grant).await,
            Cmd::Upload(seeds, dest) => self.start_hashing(seeds, dest),
            Cmd::Prepared(prepared) => self.on_prepared(prepared).await,
            Cmd::Download { offer_id, items } => {
                for (row, item) in items {
                    self.downs.push_back(DownJob {
                        row,
                        offer_id: offer_id.clone(),
                        item,
                    });
                }
                self.pump().await;
            }
            Cmd::Cancel(row) => self.cancel(row).await,
            Cmd::BatchAck(ack) => self.on_batch_ack(ack).await,
            Cmd::FileResult(result) => self.on_file_result(result),
        }
    }

    /// A new signaling epoch (or none): the relay pairs file sockets per epoch, so the old
    /// socket goes (stopping what ran on it) and queued work uses one for the new epoch.
    async fn bind(&mut self, grant: Option<Grant>) {
        self.seal = grant.as_ref().and_then(|grant| grant.seal.clone());
        self.grant = grant;
        if self.conn.is_some() {
            self.socket_lost(false);
        }
        // The host forgot every announced batch when it rebound: untouched batches are
        // announced again, and one that already lost or finished a file cannot be completed.
        let ids: Vec<String> = self.batches.keys().cloned().collect();
        for id in ids {
            self.reannounce(&id);
        }
        self.pump().await;
    }

    /// Start whatever is waiting: open the socket, then the next upload and download.
    pub(super) async fn pump(&mut self) {
        let busy = self.up.is_some() || self.down.is_some() || !self.settling.is_empty();
        if self.ups.is_empty() && self.downs.is_empty() && !busy {
            return;
        }
        if self.grant.is_none() {
            return;
        }
        if self.conn.is_none() {
            if self.reconnect_at.is_none() {
                self.open().await;
            }
            return;
        }
        if !self.conn.as_ref().is_some_and(|conn| conn.peer) {
            return;
        }
        if self.up.is_none() {
            self.next_upload().await;
        }
        if self.down.is_none() {
            if let Some(job) = self.downs.pop_front() {
                self.start_download(job).await;
            }
        }
    }

    async fn open(&mut self) {
        let Some(grant) = self.grant.clone() else {
            return;
        };
        self.mark_waiting(FileState::Connecting);
        let url = grant.endpoint.ws_url("/file-ws", Some(&grant.query));
        match timeout(OPEN_WAIT, connect(&url, &grant.ticket)).await {
            Ok(Some((sink, source))) => {
                let now = Instant::now();
                self.failures = 0;
                self.conn = Some(Conn {
                    sink,
                    source,
                    peer: false,
                    peer_deadline: now + PEER_WAIT,
                    next_ping: now + PING_EVERY,
                    idle_since: now,
                    last_rx: now,
                });
            }
            _ => self.open_failed(),
        }
    }

    fn open_failed(&mut self) {
        self.failures += 1;
        if self.failures >= OPEN_TRIES {
            self.failures = 0;
            self.fail_queued("no-peer");
        } else {
            self.reconnect_at =
                Some(Instant::now() + Duration::from_secs(u64::from(self.failures)));
        }
    }

    fn mark_waiting(&self, state: FileState) {
        let rows = self
            .ups
            .iter()
            .map(|job| job.row)
            .chain(self.downs.iter().map(|job| job.row));
        for row in rows {
            self.shared.update(row, |row| {
                if row.state == FileState::Queued {
                    row.state = state;
                }
            });
        }
    }

    pub(super) fn alloc_tid(&mut self) -> u32 {
        let tid = self.next_tid;
        self.next_tid = self.next_tid.checked_add(1).unwrap_or(1);
        tid
    }

    pub(super) async fn send_bytes(&mut self, bytes: Vec<u8>) -> bool {
        let Some(conn) = self.conn.as_mut() else {
            return false;
        };
        if conn.sink.send(Message::Binary(bytes.into())).await.is_ok() {
            return true;
        }
        self.socket_lost(true);
        false
    }

    async fn on_message(&mut self, item: Item) {
        if let Some(conn) = self.conn.as_mut().filter(|_| from_the_pc(&item)) {
            conn.last_rx = Instant::now();
        }
        match item {
            Some(Ok(Message::Text(text))) => self.on_text(text.as_str()).await,
            Some(Ok(Message::Binary(bytes))) => self.on_packet(&bytes).await,
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => self.socket_lost(true),
            Some(Ok(_)) => {}
        }
        if self.conn.is_none() && self.reconnect_at.is_none() {
            self.pump().await;
        }
    }

    async fn on_text(&mut self, text: &str) {
        let Ok(message) = serde_json::from_str::<Value>(text) else {
            return;
        };
        if message["type"] == "file-peer" {
            if let Some(conn) = self.conn.as_mut() {
                conn.peer = message["present"] == true;
                if !conn.peer {
                    conn.peer_deadline = Instant::now() + PEER_WAIT;
                }
            }
            self.pump().await;
        }
    }

    async fn on_packet(&mut self, bytes: &[u8]) {
        let Ok(packet) = wire::parse(bytes) else {
            self.protocol_error().await;
            return;
        };
        let tid = packet.transfer_id;
        let up = self.up.as_ref().is_some_and(|a| a.tid == tid)
            || self.offered.iter().any(|a| a.tid == tid)
            || self.settling.iter().any(|a| a.tid == tid);
        let down = self
            .down
            .as_ref()
            .is_some_and(|a| a.tid == packet.transfer_id);
        if up && packet.kind != wire::REQUEST {
            self.on_upload_packet(packet).await;
        } else if down {
            self.on_download_packet(packet).await;
        }
        // Anything else is late for a transfer that already ended (a CANCEL that crossed ours).
    }

    async fn protocol_error(&mut self) {
        if self.up.is_some() {
            self.abort_upload("unexpected").await;
        }
        if self.down.is_some() {
            self.abort_download("unexpected").await;
        }
    }

    async fn on_tick(&mut self) {
        let now = Instant::now();
        if self.reconnect_at.is_some_and(|at| now >= at) {
            self.reconnect_at = None;
            self.pump().await;
        }
        if let Some(conn) = self.conn.as_mut() {
            if now >= conn.next_ping {
                conn.next_ping = now + PING_EVERY;
                let ping = Message::Text(r#"{"type":"ping"}"#.into());
                if conn.sink.send(ping).await.is_err() {
                    self.socket_lost(true);
                    return;
                }
            }
        }
        if self
            .conn
            .as_ref()
            .is_some_and(|c| !c.peer && now >= c.peer_deadline)
        {
            self.fail_queued("no-peer");
            self.close_socket();
            return;
        }
        self.confirm_timers(now);
        self.batch_timers(now).await;
        self.ack_if_due(now).await;
        if self.host_silent(now) {
            self.host_went_silent();
            return;
        }
        if self.supersede_waiting_drop(now).await {
            self.pump().await;
        }
        self.idle_check(now);
    }

    /// A transfer waits on the PC and nothing has come in for too long.
    fn host_silent(&self, now: Instant) -> bool {
        let Some(conn) = self.conn.as_ref() else {
            return false;
        };
        // Files all sent and the PC unpacking or asking a question: it may be quiet for long.
        let finishing = self.up.as_ref().is_some_and(|a| a.finishing);
        let sending =
            (self.up.is_some() && !finishing) || self.down.is_some() || !self.offered.is_empty();
        let limit = if sending {
            HOST_SILENCE
        } else if finishing || !self.settling.is_empty() {
            SETTLE_SILENCE
        } else {
            return false;
        };
        now.saturating_duration_since(conn.last_rx) >= limit
    }

    /// The PC stopped answering: every row waiting on it ends with a visible error rather than
    /// staying "sending" for ever, and the socket is dropped so a later try starts clean.
    pub(super) fn host_went_silent(&mut self) {
        self.conn = None;
        self.fail_active("timeout");
        self.fail_queued("timeout");
    }

    fn idle_check(&mut self, now: Instant) {
        let busy = self.up.is_some()
            || !self.settling.is_empty()
            || self.down.is_some()
            || !self.ups.is_empty()
            || !self.downs.is_empty();
        if let Some(conn) = self.conn.as_mut() {
            if busy {
                conn.idle_since = now;
            } else if now.duration_since(conn.idle_since) >= IDLE_CLOSE {
                self.close_socket();
            } else {
                // Nothing waits on the PC, so its silence is not counted from before the next
                // transfer starts.
                conn.last_rx = now;
            }
        }
    }

    pub(super) fn touch(&mut self) {
        if let Some(conn) = self.conn.as_mut() {
            conn.idle_since = Instant::now();
        }
    }

    fn close_socket(&mut self) {
        self.conn = None;
    }

    /// The socket is gone: what ran on it stops, queued work reconnects.
    pub(super) fn socket_lost(&mut self, counts: bool) {
        let was_open = self.conn.take().is_some();
        self.fail_active("disconnected");
        let queued = !self.ups.is_empty() || !self.downs.is_empty();
        if was_open && counts && queued {
            self.reconnect_at = Some(Instant::now() + Duration::from_secs(1));
        }
    }

    async fn cancel(&mut self, row: u64) {
        self.cancel_upload(row).await;
        self.cancel_download(row).await;
        self.pump().await;
    }
}

/// Whether a message proves the PC is there. The relay answers our pings (`pong`) and reports the
/// peer (`file-peer`) itself, so those say nothing about a PC that stopped answering.
fn from_the_pc(item: &Item) -> bool {
    match item {
        Some(Ok(Message::Text(text))) => !matches!(
            serde_json::from_str::<Value>(text.as_str())
                .ok()
                .as_ref()
                .and_then(|message| message["type"].as_str()),
            Some("pong" | "file-peer")
        ),
        Some(Ok(Message::Binary(_))) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_pc_sends_counts_as_its_answer_not_the_relay_s_pong() {
        let text = |t: &str| Some(Ok(Message::Text(t.into())));
        assert!(!from_the_pc(&text(r#"{"type":"pong"}"#)));
        assert!(!from_the_pc(&text(r#"{"type":"file-peer","present":true}"#)));
        assert!(from_the_pc(&text(r#"{"type":"file-batch-ack"}"#)));
        assert!(from_the_pc(&Some(Ok(Message::Binary(vec![1, 2].into())))));
    }
}
