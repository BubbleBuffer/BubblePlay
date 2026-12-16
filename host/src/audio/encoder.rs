//! Opus encoding of 10 ms or 20 ms stereo frames for the host audio stream.

use anyhow::{ensure, Context, Result};

use super::wire::{FRAME_SAMPLES, FRAME_SAMPLES_20MS, MAX_PAYLOAD_BYTES, SAMPLE_RATE};

/// Interleaved f32 samples in one 10 ms stereo frame.
pub const FRAME_LEN: usize = FRAME_SAMPLES as usize * 2;
/// Interleaved f32 samples in one 20 ms stereo frame.
const FRAME_LEN_20MS: usize = FRAME_SAMPLES_20MS as usize * 2;
const BITRATE_BPS: i32 = 128_000;

/// Application Audio, 128 kbps, stereo, no in-band FEC, no DTX. Variable bit rate, or constant
/// on a sealed WSS stream (see [`OpusEncoder::new_constant_rate`]).
pub struct OpusEncoder {
    inner: opus::Encoder,
    scratch: Vec<u8>,
}

impl OpusEncoder {
    pub fn new() -> Result<Self> {
        Self::with_rate_mode(false)
    }

    /// The encoder of a sealed WSS stream at today's 128 kbps, but constant: the relay sees every
    /// packet's size, and a variable rate would leak speech patterns through them.
    pub fn new_constant_rate() -> Result<Self> {
        Self::with_rate_mode(true)
    }

    fn with_rate_mode(constant: bool) -> Result<Self> {
        let mut inner = opus::Encoder::new(
            SAMPLE_RATE,
            opus::Channels::Stereo,
            opus::Application::Audio,
        )
        .context("create opus encoder")?;
        inner
            .set_bitrate(opus::Bitrate::Bits(BITRATE_BPS))
            .context("set opus bitrate")?;
        inner.set_vbr(!constant).context("set opus vbr")?;
        inner.set_inband_fec(false).context("disable opus fec")?;
        inner.set_dtx(false).context("disable opus dtx")?;
        Ok(Self {
            inner,
            scratch: vec![0; MAX_PAYLOAD_BYTES],
        })
    }

    /// Encodes exactly one frame: 10 ms (480 stereo samples) or 20 ms (960), interleaved.
    pub fn encode(&mut self, pcm: &[f32]) -> Result<Vec<u8>> {
        ensure!(
            pcm.len() == FRAME_LEN || pcm.len() == FRAME_LEN_20MS,
            "opus frame needs {FRAME_LEN} or {FRAME_LEN_20MS} samples, got {}",
            pcm.len()
        );
        let len = self
            .inner
            .encode_float(pcm, &mut self.scratch)
            .context("encode opus frame")?;
        Ok(self.scratch[..len].to_vec())
    }
}

/// Collects 48 kHz stereo frames and hands out whole frames of a fixed length.
pub struct FrameAssembler {
    pending: Vec<f32>,
    /// Interleaved samples per frame.
    frame_len: usize,
}

impl Default for FrameAssembler {
    fn default() -> Self {
        Self::new(FRAME_SAMPLES)
    }
}

impl FrameAssembler {
    /// `frame_samples` is samples per channel: 480 (10 ms) or 960 (20 ms).
    pub fn new(frame_samples: u16) -> Self {
        Self {
            pending: Vec::new(),
            frame_len: usize::from(frame_samples) * 2,
        }
    }

    pub fn push(&mut self, frames: &[[f32; 2]]) {
        for frame in frames {
            self.pending.extend_from_slice(frame);
        }
    }

    /// Removes and returns the next complete frame, if one is buffered.
    pub fn pop(&mut self) -> Option<Vec<f32>> {
        if self.pending.len() < self.frame_len {
            return None;
        }
        Some(self.pending.drain(..self.frame_len).collect())
    }

    pub fn clear(&mut self) {
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_frame(phase: &mut f32) -> Vec<f32> {
        let mut out = Vec::with_capacity(FRAME_LEN);
        for _ in 0..FRAME_SAMPLES {
            let v = (*phase).sin() * 0.25;
            out.push(v);
            out.push(v);
            *phase += 2.0 * std::f32::consts::PI * 440.0 / SAMPLE_RATE as f32;
        }
        out
    }

    #[test]
    fn encoder_turns_each_480_sample_frame_into_one_packet() {
        let mut enc = OpusEncoder::new().expect("encoder");
        let mut phase = 0.0f32;
        for _ in 0..20 {
            let packet = enc.encode(&sine_frame(&mut phase)).expect("encode");
            assert!(!packet.is_empty());
            assert!(
                packet.len() <= MAX_PAYLOAD_BYTES,
                "packet {} bytes",
                packet.len()
            );
            let samples = opus::packet::get_nb_samples(&packet, SAMPLE_RATE).expect("packet");
            assert_eq!(samples, FRAME_SAMPLES as usize);
        }
    }

    /// The constant-rate encoder of a sealed stream sends packets of one size whatever the audio
    /// is (the relay sees sizes); the default encoder's sizes follow the audio.
    #[test]
    fn constant_rate_encoder_hides_the_audio_in_the_packet_sizes() {
        let mut phase = 0.0f32;
        let tone = sine_frame(&mut phase);
        let hush = vec![0.000_1f32; FRAME_LEN];
        let noise: Vec<f32> = (0..FRAME_LEN)
            .map(|i| (((i * 7919) % 2003) as f32 / 2003.0 - 0.5) * 1.2)
            .collect();
        let sizes = |mut enc: OpusEncoder| -> Vec<usize> {
            let mut out = Vec::new();
            for _ in 0..20 {
                for frame in [&tone, &hush, &noise] {
                    out.push(enc.encode(frame).expect("encode").len());
                }
            }
            out
        };
        let constant = sizes(OpusEncoder::new_constant_rate().expect("encoder"));
        assert!(constant.iter().skip(3).all(|size| *size == constant[3]));
        let variable = sizes(OpusEncoder::new().expect("encoder"));
        assert!(variable.iter().skip(3).any(|size| *size != variable[3]));
    }

    #[test]
    fn encoder_rejects_frames_of_the_wrong_length() {
        let mut enc = OpusEncoder::new().expect("encoder");
        assert!(enc.encode(&[0.0; FRAME_LEN - 2]).is_err());
        assert!(enc.encode(&[0.0; FRAME_LEN + 2]).is_err());
        // Mono-length input is not a stereo 10 ms frame.
        assert!(enc.encode(&[0.0; FRAME_LEN / 2]).is_err());
    }

    #[test]
    fn encoder_packets_decode_back_to_480_stereo_samples() {
        let mut enc = OpusEncoder::new().expect("encoder");
        let mut dec = opus::Decoder::new(SAMPLE_RATE, opus::Channels::Stereo).expect("decoder");
        let mut phase = 0.0f32;
        let mut out = vec![0f32; FRAME_LEN];
        let mut decoded_any_energy = false;
        for _ in 0..10 {
            let packet = enc.encode(&sine_frame(&mut phase)).expect("encode");
            let n = dec.decode_float(&packet, &mut out, false).expect("decode");
            assert_eq!(n, FRAME_SAMPLES as usize);
            decoded_any_energy |= out.iter().any(|s| s.abs() > 0.01);
        }
        assert!(decoded_any_energy, "decoded sine should not be silent");
    }

    #[test]
    fn assembler_yields_whole_frames_only() {
        let mut asm = FrameAssembler::default();
        asm.push(&vec![[0.5, -0.5]; 300]);
        assert!(asm.pop().is_none());
        asm.push(&vec![[0.25, 0.25]; 300]);
        let first = asm.pop().expect("480 frames buffered");
        assert_eq!(first.len(), FRAME_LEN);
        assert_eq!(&first[..2], &[0.5, -0.5]);
        assert!(asm.pop().is_none(), "120 frames remain");
        asm.push(&vec![[0.0, 0.0]; 360]);
        let second = asm.pop().expect("second frame");
        assert_eq!(second.len(), FRAME_LEN);
        assert!(asm.pop().is_none());
    }

    #[test]
    fn assembler_clear_drops_partial_frames() {
        let mut asm = FrameAssembler::default();
        asm.push(&vec![[1.0, 1.0]; 100]);
        asm.clear();
        asm.push(&vec![[0.0, 0.0]; FRAME_SAMPLES as usize]);
        let frame = asm.pop().expect("frame");
        assert!(frame.iter().all(|s| *s == 0.0));
    }
}
