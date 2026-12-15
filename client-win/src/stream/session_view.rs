//! The part of the session state the media pipeline owns: link, quality, statistics.
use super::stats::SessionStats;
use crate::{
    media::Codec,
    model::{Link, Quality, Session, Stats},
    net::{InputLink, NetState},
};

pub(super) fn media_session(stats: &SessionStats, input: &InputLink) -> Session {
    let sample = stats.snapshot();
    let net = stats.transport.snapshot();
    let rtt = input.snapshot().rtt_p50_ms.unwrap_or(0.0);
    Session {
        quality: Quality::Sharp,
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
            rtt_ms: rtt.round() as u32,
            decode_ms: sample.recv_to_decode_p50_ms.unwrap_or(0.0) as f32,
            dropped: sample.totals.dropped as u32,
            transport: stats.transport.transport_name().into(),
            codec: sample.codec.map_or("", Codec::name).into(),
            ..Default::default()
        },
        ..Default::default()
    }
}
