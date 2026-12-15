//! What the session screen reads besides the monitors: the link, the notice and the numbers.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    #[default]
    Live,
    Reconnecting {
        attempt: u32,
        secs: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionNotice {
    /// Input to an elevated window is blocked until Admin mode is on.
    AdminRequired,
    /// UAC prompt or sign-in screen on the PC.
    SecureDesktop,
    /// The PC's Admin mode helper is not answering.
    AdminUnavailable,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Stats {
    pub resolution: String,
    pub fps: f32,
    pub bitrate_mbps: f32,
    pub rtt_ms: u32,
    pub decode_ms: f32,
    pub dropped: u32,
    pub transport: String,
    pub codec: String,
    /// How the media travels: the ICE pair of a WebRTC stream (`host->srflx`); empty over WSS.
    #[serde(default)]
    pub route: String,
    /// Jitter of the video packets in ms; 0 when the stream is not WebRTC.
    #[serde(default)]
    pub jitter_ms: f32,
    /// Share of video packets lost since the stream started, in percent; 0 when not WebRTC.
    #[serde(default)]
    pub loss_percent: f32,
    /// Recent frame times in ms, oldest first, for the sparkline.
    pub frame_ms: Vec<f32>,
}
