//! E2E only (feature `test-hooks`): a 440 Hz tone replaces the loopback device, so a runner with no
//! sound device still sends audio through the real assembler, silence gate, Opus encoder, sink and sealing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tracing::info;

use super::Pipeline;

/// Feeds the tone to the pipeline in 10 ms pieces until `stop` is set.
pub(super) fn run(pipe: &mut Pipeline, stop: &AtomicBool) {
    info!("test tone replaces the loopback capture");
    let mut phase = 0.0f32;
    let mut tone: Vec<[f32; 2]> = Vec::new();
    let mut next = Instant::now();
    while !stop.load(Ordering::Acquire) {
        tone.clear();
        for _ in 0..480 {
            let sample = 0.25 * (phase * std::f32::consts::TAU).sin();
            phase = (phase + 440.0 / 48_000.0).fract();
            tone.push([sample, sample]);
        }
        pipe.push_stereo(&tone, Instant::now());
        next += Duration::from_millis(10);
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
}
