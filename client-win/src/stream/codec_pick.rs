//! Which codec a session decodes, and why it cannot when none works.

use crate::{
    media::{Codec, NoHardwareVideoDecoder},
    net,
};
use anyhow::Result;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

pub(super) fn pick_codec(device: &ID3D11Device, transport: net::TransportChoice) -> Result<Codec> {
    let mut failed: Vec<String> = Vec::new();
    let mut available = |codec: Codec| -> Result<bool> {
        match crate::media::hardware_decoder_available(codec, device) {
            Err(error) if error.is::<NoHardwareVideoDecoder>() => {
                if crate::media::soft_decode_enabled(codec) {
                    return Ok(true);
                }
                let check = error
                    .downcast_ref::<NoHardwareVideoDecoder>()
                    .map_or("unknown check", NoHardwareVideoDecoder::failed_check);
                failed.push(format!("{} failed the {check} check", codec.name()));
                Ok(false)
            }
            other => other,
        }
    };
    if transport != net::TransportChoice::Wss && available(Codec::Hevc)? {
        return Ok(Codec::Hevc);
    }
    if available(Codec::H264)? {
        return Ok(Codec::H264);
    }
    let adapter = crate::media::adapter_name(device);
    Err(anyhow::Error::new(NoHardwareVideoDecoder {
        codec: Codec::H264,
        reason: "the session adapter has no usable D3D11/NV12 decoder",
    })
    .context(format!("adapter {adapter}: {}", failed.join(", "))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0},
            Direct3D11::{D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION},
        },
    };

    /// A software device without video support, which every runner can create.
    fn warp_device() -> ID3D11Device {
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
            .expect("WARP device");
        }
        device.expect("device")
    }

    /// A machine without a decoder gets an error that says which check failed, for which codec
    /// and on which adapter, so the app log can name them. WARP has no GPU video decoder.
    #[test]
    fn a_missing_decoder_error_names_the_adapter_the_codec_and_the_failed_check() {
        let device = warp_device();
        let error =
            pick_codec(&device, net::TransportChoice::Wss).expect_err("WARP decodes no H.264");
        assert!(error.is::<NoHardwareVideoDecoder>());
        let text = format!("{error:#}");
        let adapter = crate::media::adapter_name(&device);
        assert!(text.contains(&format!("adapter {adapter}")), "{text}");
        assert!(text.contains("H.264 failed the"), "{text}");
        assert!(text.contains("check"), "{text}");
    }
}
