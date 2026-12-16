//! The part of the session state the media pipeline owns: link, quality, statistics.
use std::sync::Arc;

use super::{player::StreamSession, stats::SessionStats};
use crate::{
    media::Codec,
    model::{session_parts::CursorAt, Link, Quality, Session, Stats},
    net::{CursorFeed, InputLink, NetState},
};

/// The session's cursor path to the shell.
pub fn cursor_feed(session: &StreamSession) -> &Arc<CursorFeed> {
    session.input_link.cursor_feed()
}

/// Seconds the PC has been asking its owner whether this session may start (ask-first access),
/// or `None` when it is not asking: the session is connecting, streaming or over.
pub fn approval_wait_secs(session: &StreamSession) -> Option<u32> {
    session.stats.transport.approval_wait_secs()
}

pub(super) fn media_session(stats: &SessionStats, input: &InputLink) -> Session {
    let sample = stats.snapshot();
    let net = stats.transport.snapshot();
    let rtp = stats.transport.rtp_quality().unwrap_or_default();
    let snapshot = input.snapshot();
    let rtt = snapshot.rtt_p50_ms.unwrap_or(0.0);
    let cursor = snapshot.cursor.filter(|c| c.visible && c.in_bounds).map(|c| CursorAt {
        x: f32::from(c.x) / 65_535.0,
        y: f32::from(c.y) / 65_535.0,
    });
    Session {
        cursor,
        quality: Quality::High,
        link: if net.state == NetState::Streaming {
            Link::Live
        } else {
            Link::Reconnecting {
                attempt: net.attempts as u32,
                secs: 0,
            }
        },
        rtt_ms: rtt.round() as u32,
        stats: Stats {
            resolution: format!("{} × {}", sample.width, sample.height),
            fps: sample.presented_fps as f32,
            bitrate_mbps: net.received_mbps as f32,
            rtt_ms: rtt.round() as u32,
            decode_ms: sample.recv_to_decode_p50_ms.unwrap_or(0.0) as f32,
            dropped: sample.totals.dropped as u32,
            transport: stats.transport.transport_name().into(),
            encryption: stats.transport.encryption_label().into(),
            codec: sample.codec.map_or("", Codec::name).into(),
            route: stats.transport.route(),
            jitter_ms: rtp.0,
            loss_percent: rtp.1,
            ..Default::default()
        },
        ..Default::default()
    }
}
