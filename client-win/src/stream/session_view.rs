//! The part of the session state the media pipeline owns: link, quality, statistics.
use std::sync::Arc;

use super::{player::StreamSession, stats::SessionStats};
use crate::{
    media::Codec,
    model::{
        session_parts::{ConnectStage, CursorAt},
        Link, Quality, Session, Stats,
    },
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

/// What the connection is doing: first setup, streaming, or re-establishing a picture.
fn link(state: NetState, streamed: bool, attempts: u64) -> Link {
    if state == NetState::Streaming {
        return Link::Live;
    }
    if streamed {
        return Link::Reconnecting {
            attempt: attempts as u32,
            secs: 0,
        };
    }
    let stage = match state {
        NetState::MediaHandshake => ConnectStage::Pc,
        NetState::Starting => ConnectStage::Video,
        _ => ConnectStage::Relay,
    };
    Link::Connecting { stage }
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
        link: link(net.state, stats.transport.streamed(), net.attempts),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_names_the_first_connect_stage_and_reconnects_only_after_a_picture() {
        for (state, stage) in [
            (NetState::Idle, ConnectStage::Relay),
            (NetState::Signaling, ConnectStage::Relay),
            (NetState::Backoff, ConnectStage::Relay),
            (NetState::Stopped, ConnectStage::Relay),
            (NetState::MediaHandshake, ConnectStage::Pc),
            (NetState::Starting, ConnectStage::Video),
        ] {
            assert_eq!(link(state, false, 0), Link::Connecting { stage });
        }
        assert_eq!(link(NetState::Streaming, false, 0), Link::Live);
        for state in [
            NetState::Idle,
            NetState::Signaling,
            NetState::MediaHandshake,
            NetState::Starting,
            NetState::Backoff,
            NetState::Stopped,
        ] {
            assert_eq!(
                link(state, true, 3),
                Link::Reconnecting {
                    attempt: 3,
                    secs: 0,
                }
            );
        }
        assert_eq!(link(NetState::Streaming, true, 3), Link::Live);
    }
}
