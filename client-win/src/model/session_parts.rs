//! What the session screen reads besides the monitors: the link, the notice and the numbers.

use serde::{Deserialize, Serialize};

use super::files::FilesState;
use super::{Monitor, Quality, SecureDesktop, StreamMode};

/// What a first connection is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectStage {
    /// The relay to answer.
    Relay,
    /// The PC to answer.
    Pc,
    /// The first picture.
    Video,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    #[default]
    Live,
    /// A first connection still setting up; no picture has been shown yet.
    Connecting { stage: ConnectStage },
    /// A session that had a picture is re-establishing it.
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

/// The part of the desktop the picture on screen is while the host sends a crop (sharp zoom):
/// fractions of the desktop, and the desktop's size in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SharpCrop {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub desktop_w: u32,
    pub desktop_h: u32,
}

/// Where the PC's cursor is, as fractions of the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CursorAt {
    pub x: f32,
    pub y: f32,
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
    /// "End to end" or "Relay can read"; empty when unknown (the row is then not shown).
    #[serde(default)]
    pub encryption: String,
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Session {
    pub pc_id: String,
    pub pc_name: String,
    pub mode: StreamMode,
    pub rtt_ms: u32,
    pub monitors: Vec<Monitor>,
    pub monitor: usize,
    /// A monitor pick is waiting for the host to switch.
    #[serde(default)]
    pub monitor_pending: bool,
    /// The last monitor pick the host refused or failed, as shown to the user.
    #[serde(default)]
    pub monitor_error: Option<String>,
    pub quality: Quality,
    /// Whether the quality picker can change anything here (a live socket).
    #[serde(default)]
    pub quality_controls_available: bool,
    /// The host offers Follow active window.
    #[serde(default)]
    pub follow_window_available: bool,
    /// Follow active window is on, as the host last said.
    #[serde(default)]
    pub follow_window: bool,
    pub audio: bool,
    /// Whether the audio toggle can change anything here.
    #[serde(default)]
    pub audio_controls_available: bool,
    /// The PC sent a clipboard that is not on this computer's clipboard yet (the web viewer's
    /// "Copy remote clipboard" button).
    #[serde(default)]
    pub clipboard_pending: bool,
    /// File transfer with the PC: the offer, the transfers and whether they can start.
    #[serde(default)]
    pub files: FilesState,
    /// Input capture (driven by the input module later).
    pub captured: bool,
    /// The release chord was used: the pointer stays with the viewer until the chord is used again.
    #[serde(default)]
    pub released: bool,
    pub link: Link,
    pub notice: Option<SessionNotice>,
    /// The secure desktop on screen and what this viewer may do there.
    #[serde(default)]
    pub secure: Option<SecureDesktop>,
    /// The picture on screen is this part of the desktop (sharp zoom); `None` is the whole desktop.
    #[serde(default)]
    pub crop: Option<SharpCrop>,
    /// The PC's cursor, when it shows one on the picture.
    #[serde(default)]
    pub cursor: Option<CursorAt>,
    pub stats: Stats,
}
