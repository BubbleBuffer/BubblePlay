//! Hardware video decode and presentation for the Windows client (WSS v4).
//!
//! Data flow: the session thread passes Annex-B access units to a
//! [`DecodeBackend`] (usually [`MfBackend`]), which returns NV12 textures on the
//! shared shell device. Decoded frames go to a [`video::FrameSink`] (the mailbox), and
//! [`VideoRenderer`] draws the newest one as the shell's `VideoLayer`. Nothing
//! here depends on the transport, and nothing copies frames to the CPU.
//!
//! Threads: `MediaRuntime` per thread, decode on one thread, drawing on the UI
//! thread. The session module owns the threads and connects their channels.

mod backend;
mod diagnose;
mod layout;
mod mf;
mod runtime;
#[cfg(feature = "soft-decode")]
mod soft;
#[cfg(feature = "soft-decode")]
mod soft_draw;
mod stats;
mod video;

#[cfg(test)]
mod tests;

pub use backend::{Codec, DecodeBackend, DecodedFrame};
pub use diagnose::adapter_name;
pub use mf::{
    availability_report, hardware_decoder_available, resolve_codec, CodecRequest, MfBackend,
    NoHardwareVideoDecoder,
};
pub use runtime::MediaRuntime;
pub use stats::{MediaStats, StatsSnapshot};
pub use video::VideoRenderer;

/// True when a test build was told (feature `soft-decode` and `BUBBLEPLAY_SOFT_DECODE=1`) to
/// decode this codec in software because the machine has no hardware decoder. Always false in
/// a build without the feature, so release behaviour has no fallback.
pub fn soft_decode_enabled(codec: Codec) -> bool {
    #[cfg(feature = "soft-decode")]
    {
        codec == Codec::H264 && soft::enabled()
    }
    #[cfg(not(feature = "soft-decode"))]
    {
        let _ = codec;
        false
    }
}

/// The decoder for a session: the hardware one, or in a test build with the software switch on
/// the Media Foundation software H.264 decoder when the hardware one is missing.
pub fn open_decoder(
    codec: Codec,
    device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
    width: u32,
    height: u32,
) -> anyhow::Result<Box<dyn DecodeBackend>> {
    match MfBackend::new(codec, device, width, height) {
        Ok(backend) => Ok(Box::new(backend)),
        #[cfg(feature = "soft-decode")]
        Err(error) if error.is::<NoHardwareVideoDecoder>() && soft_decode_enabled(codec) => {
            Ok(Box::new(soft::SoftBackend::new(device, width, height)?))
        }
        Err(error) => Err(error),
    }
}
