//! Transport counters and state, shared between the net thread and any reader.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
struct Window {
    received: VecDeque<Instant>,
    gate_drops: VecDeque<Instant>,
    queue_overflows: VecDeque<Instant>,
    keyframes: VecDeque<Instant>,
    /// When each video frame arrived and how many bytes it carried, for the bitrate.
    bytes: VecDeque<(Instant, u64)>,
}

fn prune(queue: &mut VecDeque<Instant>, now: Instant) {
    while queue
        .front()
        .is_some_and(|at| now.saturating_duration_since(*at) > Duration::from_secs(1))
    {
        queue.pop_front();
    }
}
/// The video bitrate of the frames received in the last second, in megabits per second.
fn received_mbps(bytes: &mut VecDeque<(Instant, u64)>, now: Instant) -> f64 {
    while bytes
        .front()
        .is_some_and(|(at, _)| now.saturating_duration_since(*at) > Duration::from_secs(1))
    {
        bytes.pop_front();
    }
    bytes.iter().map(|(_, size)| *size).sum::<u64>() as f64 * 8.0 / 1e6
}
fn note(queue: &mut VecDeque<Instant>, at: Instant) {
    prune(queue, at);
    if queue.len() >= 8192 {
        queue.pop_front();
    }
    queue.push_back(at);
}

/// Where the transport is in its cycle. Readable at any time.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetState {
    #[default]
    Idle = 0,
    Signaling = 1,
    MediaHandshake = 2,
    Starting = 3,
    Streaming = 4,
    Backoff = 5,
    Stopped = 6,
}

impl NetState {
    fn from_u8(value: u8) -> NetState {
        match value {
            1 => NetState::Signaling,
            2 => NetState::MediaHandshake,
            3 => NetState::Starting,
            4 => NetState::Streaming,
            5 => NetState::Backoff,
            6 => NetState::Stopped,
            _ => NetState::Idle,
        }
    }
}

/// Live counters. Create one per session with [`TransportStats::new`], share it
/// through an `Arc`, and pass it to [`crate::net::run`].
#[derive(Debug, Default)]
pub struct TransportStats {
    pub(crate) state: AtomicU8,
    streamed: AtomicBool,
    pub(crate) attempts: AtomicU64,
    pub(crate) established: AtomicU64,
    pub(crate) local_epoch: AtomicU64,
    pub(crate) frames_received: AtomicU64,
    pub(crate) frames_accepted: AtomicU64,
    pub(crate) gate_drops: AtomicU64,
    pub(crate) queue_overflows: AtomicU64,
    pub(crate) rejected_packets: AtomicU64,
    pub(crate) rejected_controls: AtomicU64,
    pub(crate) bpa1_ignored: AtomicU64,
    pub(crate) bpa1_delivered: AtomicU64,
    pub(crate) acks_sent: AtomicU64,
    pub(crate) keyframe_requests: AtomicU64,
    pub(crate) heartbeats_sent: AtomicU64,
    pub(crate) decoded: AtomicU64,
    pub(crate) last_decoded_seq: AtomicU64,
    pub(crate) stale_feedback: AtomicU64,
    /// The WSS media of this connection is sealed end to end (decided at the handshake).
    pub(crate) media_sealed: AtomicBool,
    /// File transfers of this session are sealed end to end (`file-aead-v1` agreed).
    pub(crate) files_sealed: AtomicBool,
    last_error: Mutex<Option<String>>,
    /// Since when the PC asks its owner about this connection (ask-first access), if it does.
    approval_since: Mutex<Option<Instant>>,
    log: Mutex<Vec<String>>,
    /// Lines ever written to `log`; `new_log_lines` reads against it.
    log_total: AtomicU64,
    window: Mutex<Window>,
    pub(crate) webrtc: Mutex<super::webrtc::stats::WebRtcStats>,
}

/// A point-in-time copy of [`TransportStats`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TransportSnapshot {
    pub received_fps: f64,
    /// Video bytes received in the last second, in megabits per second (before the gate).
    pub received_mbps: f64,
    pub gate_drops_1s: u32,
    pub queue_overflows_1s: u32,
    pub keyframe_requests_1s: u32,
    pub state: NetState,
    /// Connection attempts, including the first.
    pub attempts: u64,
    /// Connections that reached the media socket `hello-ok`.
    pub established: u64,
    /// The local epoch of the current (or last) connection.
    pub local_epoch: u64,
    /// Valid BPV4 frames received (before the gate).
    pub frames_received: u64,
    /// Frames handed to the decoder.
    pub frames_accepted: u64,
    /// Frames dropped by the receive gate.
    pub gate_drops: u64,
    /// Frames dropped because the event queue was full.
    pub queue_overflows: u64,
    /// Binary messages refused by the BPV4 parser.
    pub rejected_packets: u64,
    /// Text messages refused on the media socket.
    pub rejected_controls: u64,
    /// BPA1 audio messages ignored.
    pub bpa1_ignored: u64,
    /// BPA1 audio packets opened (when sealed) and handed to the audio decoder.
    pub bpa1_delivered: u64,
    pub acks_sent: u64,
    /// Keyframe requests sent after throttling.
    pub keyframe_requests: u64,
    pub heartbeats_sent: u64,
    /// Decoder feedback that was current.
    pub decoded: u64,
    /// Sequence of the last decoded frame, if any frame has been decoded.
    pub last_decoded_seq: Option<u32>,
    /// Feedback from an older local epoch, ignored.
    pub stale_feedback: u64,
}

impl TransportStats {
    /// What the stream stats panel says about relay encryption: "End to end" only when the media
    /// is protected (WebRTC, or WSS with the media sealed) and file sealing is agreed for the
    /// session, "Relay can read" otherwise.
    pub fn encryption_label(&self) -> &'static str {
        let media = self.transport_name() == "WebRTC" || self.media_sealed.load(Relaxed);
        if media && self.files_sealed.load(Relaxed) {
            "End to end"
        } else {
            "Relay can read"
        }
    }
    /// What the handshake decided for this connection's media and files.
    pub(crate) fn set_sealed(&self, media: bool, files: bool) {
        self.media_sealed.store(media, Relaxed);
        self.files_sealed.store(files, Relaxed);
    }
    pub fn transport_name(&self) -> &'static str {
        if self
            .webrtc
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .selected_transport
            .as_deref()
            == Some("webrtc")
        {
            "WebRTC"
        } else {
            "WSS v4"
        }
    }
    /// The ICE pair of a WebRTC stream (`host->srflx`); empty over WSS or before one is chosen.
    pub fn route(&self) -> String {
        let rtc = self.webrtc.lock().unwrap_or_else(|e| e.into_inner());
        if rtc.selected_transport.as_deref() != Some("webrtc") {
            return String::new();
        }
        rtc.selected_candidate_pair_type.clone().unwrap_or_default()
    }

    /// Jitter in ms and loss in percent of the video packets of a WebRTC stream; `None` over WSS
    /// or before a packet arrived.
    pub fn rtp_quality(&self) -> Option<(f32, f32)> {
        let rtc = self.webrtc.lock().unwrap_or_else(|e| e.into_inner());
        let video = &rtc.video;
        if rtc.selected_transport.as_deref() != Some("webrtc") || video.packets == 0 {
            return None;
        }
        let expected = video.packets + video.packets_lost;
        let loss = video.packets_lost as f64 * 100.0 / expected as f64;
        Some((video.jitter_ms.unwrap_or(0.0) as f32, loss as f32))
    }
    pub fn webrtc_snapshot(&self) -> serde_json::Value {
        serde_json::to_value(&*self.webrtc.lock().unwrap_or_else(|e| e.into_inner()))
            .expect("WebRTC stats serialize")
    }
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> NetState {
        NetState::from_u8(self.state.load(Relaxed))
    }

    /// Whether this transport has reached Streaming since it was created.
    pub fn streamed(&self) -> bool {
        self.streamed.load(Relaxed)
    }

    /// Records that the PC is, or no longer is, asking its owner. The first call of a wait
    /// keeps its start time.
    pub(crate) fn set_approval_wait(&self, waiting: bool) {
        let mut since = self.approval_since.lock().unwrap_or_else(|e| e.into_inner());
        *since = if waiting { since.or(Some(Instant::now())) } else { None };
    }

    /// Whole seconds the PC has been asking its owner, or `None` when it is not.
    pub fn approval_wait_secs(&self) -> Option<u32> {
        let since = *self.approval_since.lock().unwrap_or_else(|e| e.into_inner());
        since.map(|at| at.elapsed().as_secs() as u32)
    }

    /// The last transient or fatal error, as text.
    pub fn last_error(&self) -> Option<String> {
        self.last_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Development timing evidence: raw valid BPV4 receipt times before the gate.
    pub fn receive_timestamps(&self) -> Vec<Instant> {
        self.window
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .received
            .iter()
            .copied()
            .collect()
    }

    pub fn snapshot(&self) -> TransportSnapshot {
        let decoded = self.decoded.load(Relaxed);
        let mut guard = self.window.lock().unwrap_or_else(|p| p.into_inner());
        let window = &mut *guard;
        let now = Instant::now();
        for queue in [
            &mut window.received,
            &mut window.gate_drops,
            &mut window.queue_overflows,
            &mut window.keyframes,
        ] {
            prune(queue, now);
        }
        TransportSnapshot {
            received_fps: window.received.len() as f64,
            received_mbps: received_mbps(&mut window.bytes, now),
            gate_drops_1s: window.gate_drops.len() as u32,
            queue_overflows_1s: window.queue_overflows.len() as u32,
            keyframe_requests_1s: window.keyframes.len() as u32,
            state: self.state(),
            attempts: self.attempts.load(Relaxed),
            established: self.established.load(Relaxed),
            local_epoch: self.local_epoch.load(Relaxed),
            frames_received: self.frames_received.load(Relaxed),
            frames_accepted: self.frames_accepted.load(Relaxed),
            gate_drops: self.gate_drops.load(Relaxed),
            queue_overflows: self.queue_overflows.load(Relaxed),
            rejected_packets: self.rejected_packets.load(Relaxed),
            rejected_controls: self.rejected_controls.load(Relaxed),
            bpa1_ignored: self.bpa1_ignored.load(Relaxed),
            bpa1_delivered: self.bpa1_delivered.load(Relaxed),
            acks_sent: self.acks_sent.load(Relaxed),
            keyframe_requests: self.keyframe_requests.load(Relaxed),
            heartbeats_sent: self.heartbeats_sent.load(Relaxed),
            decoded,
            last_decoded_seq: (decoded > 0).then(|| self.last_decoded_seq.load(Relaxed) as u32),
            stale_feedback: self.stale_feedback.load(Relaxed),
        }
    }

    pub(crate) fn set_state(&self, state: NetState) {
        self.state.store(state as u8, Relaxed);
        if state == NetState::Streaming {
            self.streamed.store(true, Relaxed);
        }
    }

    pub(crate) fn record_received(&self, at: Instant, bytes: usize) {
        count(&self.frames_received);
        let mut window = self.window.lock().unwrap();
        note(&mut window.received, at);
        if window.bytes.len() >= 8192 {
            window.bytes.pop_front();
        }
        window.bytes.push_back((at, bytes as u64));
    }
    pub(crate) fn record_gate_drop(&self) {
        count(&self.gate_drops);
        note(&mut self.window.lock().unwrap().gate_drops, Instant::now());
    }
    pub(crate) fn record_overflow(&self) {
        count(&self.queue_overflows);
        note(
            &mut self.window.lock().unwrap().queue_overflows,
            Instant::now(),
        );
    }
    pub(crate) fn record_keyframe(&self) {
        count(&self.keyframe_requests);
        note(&mut self.window.lock().unwrap().keyframes, Instant::now());
    }

    /// One info line of the net log: kept (last 64) for `log_lines` and written to stderr.
    pub(crate) fn log_info(&self, line: String) {
        eprintln!("BubblePlay net: {line}");
        let mut log = self.log.lock().unwrap_or_else(|p| p.into_inner());
        if log.len() >= 64 {
            log.remove(0);
        }
        log.push(line);
        self.log_total.fetch_add(1, Relaxed);
    }

    /// The lines written since `seen` (the count this returned last time, 0 at first), newest
    /// last. Lines that already left the 64-line window are gone. Lets a local log follow the
    /// net log without depending on anything the network does.
    pub fn new_log_lines(&self, seen: &mut u64) -> Vec<String> {
        let log = self.log.lock().unwrap_or_else(|p| p.into_inner());
        let total = self.log_total.load(Relaxed);
        if total < *seen {
            *seen = 0; // a new session's stats
        }
        let fresh = (total.saturating_sub(*seen) as usize).min(log.len());
        *seen = total;
        log[log.len() - fresh..].to_vec()
    }

    /// The net log's info lines so far (newest last, at most 64).
    pub fn log_lines(&self) -> Vec<String> {
        self.log.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub(crate) fn record_error(&self, message: String) {
        *self
            .last_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(message);
    }
}

/// Increment a counter.
pub(crate) fn count(counter: &AtomicU64) {
    counter.fetch_add(1, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_log_reads_each_net_log_line_once() {
        let stats = TransportStats::new();
        let mut seen = 0;
        stats.log_info("one".into());
        stats.log_info("two".into());
        assert_eq!(stats.new_log_lines(&mut seen), ["one", "two"]);
        assert!(stats.new_log_lines(&mut seen).is_empty());
        stats.log_info("three".into());
        assert_eq!(stats.new_log_lines(&mut seen), ["three"]);
    }

    #[test]
    fn new_stats_are_idle_and_zero() {
        let stats = TransportStats::new();
        assert_eq!(stats.state(), NetState::Idle);
        let snapshot = stats.snapshot();
        assert_eq!(snapshot, TransportSnapshot::default());
        assert_eq!(snapshot.last_decoded_seq, None);
        assert_eq!(stats.last_error(), None);
    }

    #[test]
    fn state_round_trips_through_the_atomic() {
        let stats = TransportStats::new();
        for state in [
            NetState::Signaling,
            NetState::MediaHandshake,
            NetState::Starting,
            NetState::Streaming,
            NetState::Backoff,
            NetState::Stopped,
        ] {
            stats.set_state(state);
            assert_eq!(stats.state(), state);
        }
    }

    #[test]
    fn last_decoded_seq_is_only_reported_after_a_decode() {
        let stats = TransportStats::new();
        stats.last_decoded_seq.store(41, Relaxed);
        assert_eq!(stats.snapshot().last_decoded_seq, None, "no decode yet");
        count(&stats.decoded);
        stats.last_decoded_seq.store(42, Relaxed);
        assert_eq!(stats.snapshot().last_decoded_seq, Some(42));
    }

    #[test]
    fn last_error_keeps_the_most_recent_message() {
        let stats = TransportStats::new();
        stats.record_error("first".into());
        stats.record_error("second".into());
        assert_eq!(stats.last_error().as_deref(), Some("second"));
    }

    #[test]
    fn the_bitrate_is_the_video_bytes_received_in_the_last_second() {
        let stats = TransportStats::new();
        let now = Instant::now();
        // A frame older than a second no longer counts.
        if let Some(old) = now.checked_sub(Duration::from_secs(2)) {
            stats.record_received(old, 1_000_000);
        }
        stats.record_received(now, 125_000);
        stats.record_received(now, 125_000);
        assert!((stats.snapshot().received_mbps - 2.0).abs() < 1e-9);
    }
}
