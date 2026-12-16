//! What happens when a decoded frame reaches the surface the screen shows.

use std::{
    collections::BTreeMap,
    sync::{mpsc, Arc, Mutex},
    time::Instant,
};

use super::decode::FrameMeta;
use crate::net::DecoderFeedback;

/// The renderer's presented callback. It takes the frame's metadata, `store`s the generation now on
/// screen (true when it changed), runs `on_view` then, so the session screen lays the frame at its
/// own crop at once, and tells the network the frame was presented.
pub(super) fn callback(
    metadata: Arc<Mutex<BTreeMap<i64, FrameMeta>>>,
    feedback: mpsc::Sender<DecoderFeedback>,
    store: impl Fn(u32) -> bool + Send + Sync + 'static,
    on_view: Arc<dyn Fn() + Send + Sync>,
) -> Arc<dyn Fn(i64, Instant) + Send + Sync> {
    Arc::new(move |pts, _at| {
        let meta = {
            let mut entries = metadata.lock().unwrap_or_else(|e| e.into_inner());
            let meta = entries.remove(&pts);
            entries.retain(|key, _| *key > pts);
            meta
        };
        if let Some(meta) = meta {
            if store(meta.generation) {
                on_view();
            }
            feedback
                .send(DecoderFeedback::Presented {
                    local_epoch: meta.local_epoch,
                    generation: meta.generation,
                    seq: meta.seq,
                })
                .ok();
        }
    })
}
