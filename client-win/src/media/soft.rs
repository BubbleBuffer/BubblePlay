//! Software H.264 decoding for test machines with no GPU video decoder (the test VMs).
//!
//! Compiled only with the `soft-decode` cargo feature, and used only when the process also has
//! `BUBBLEPLAY_SOFT_DECODE=1` and the hardware decoder is missing. It runs Microsoft's own
//! software H.264 decoder MFT on the CPU, converts each picture to BGRA and uploads it into a
//! texture on the shared device (the test VMs have no video processor to convert on the GPU;
//! [`super::soft_draw`] paints it). Crop placement and everything before drawing is the same
//! code the hardware path feeds. Release builds do not contain it (the package workflow checks
//! for [`ENV`] in the release binaries).

use super::{
    backend::{Codec, DecodeBackend, DecodedFrame, FrameLease},
    mf::output_source_rect,
};
use anyhow::{bail, Context, Result};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{mem::ManuallyDrop, ptr};
use windows::{
    core::GUID,
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct3D11::{
                ID3D11Device, ID3D11Texture2D, D3D11_BIND_SHADER_RESOURCE, D3D11_SUBRESOURCE_DATA,
                D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
            },
            Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
        },
        Media::MediaFoundation::*,
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};

/// The process switch. The name is also the marker the package workflow looks for.
pub const ENV: &str = "BUBBLEPLAY_SOFT_DECODE";

/// CLSID_CMSH264DecoderMFT, the inbox software H.264 decoder.
const SOFT_H264_DECODER: GUID = GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);

/// Test switch: every Nth access unit is refused as if damaged, to force decoder recoveries.
const DAMAGE_ENV: &str = "BUBBLEPLAY_SOFT_DAMAGE";

pub fn enabled() -> bool {
    std::env::var(ENV).is_ok_and(|value| value == "1")
}

pub struct SoftBackend {
    transform: IMFTransform,
    device: ID3D11Device,
    /// Caller-provided output buffer; `None` when the MFT provides its own samples.
    output_sample: Option<IMFSample>,
    coded: (u32, u32),
    stride: u32,
    source_rect: RECT,
    width: u32,
    height: u32,
    draining: bool,
    drain_complete: bool,
    description: String,
}

// SAFETY: same contract as `MfBackend`: free-threaded MF objects, driven by one owner thread,
// on a multithread-protected device.
unsafe impl Send for SoftBackend {}

impl SoftBackend {
    pub fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self> {
        unsafe {
            let transform: IMFTransform =
                CoCreateInstance(&SOFT_H264_DECODER, None, CLSCTX_INPROC_SERVER)
                    .context("software H.264 decoder MFT")?;
            // Without low latency the decoder holds the newest picture until the next one
            // arrives, which a still desktop never sends: the session would see no progress.
            let attrs = transform.GetAttributes()?;
            // Best effort: the codec API can refuse on this MFT, and then the plain attribute
            // is what the decoder gets (a refusal must not stop the decoder from starting).
            if super::mf::configure_low_latency(&transform, &attrs, Codec::H264).is_err() {
                let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            input.SetUINT64(&MF_MT_FRAME_SIZE, ((width as u64) << 32) | height as u64)?;
            input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            transform
                .SetInputType(0, &input, 0)
                .context("software decoder SetInputType")?;
            let mut backend = Self {
                transform,
                device: device.clone(),
                output_sample: None,
                coded: (width, height),
                stride: width,
                source_rect: RECT::default(),
                width,
                height,
                draining: false,
                drain_complete: false,
                description: "software MF H.264 (CMSH264DecoderMFT), converted to BGRA on the CPU (test build)"
                    .to_owned(),
            };
            backend.negotiate_output()?;
            backend
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            backend
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(backend)
        }
    }

    unsafe fn negotiate_output(&mut self) -> Result<()> {
        for index in 0..64 {
            let available = match self.transform.GetOutputAvailableType(0, index) {
                Ok(value) => value,
                Err(e) if e.code() == MF_E_NO_MORE_TYPES => break,
                Err(e) => return Err(e).context("software decoder GetOutputAvailableType"),
            };
            if available.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12 {
                continue;
            }
            self.transform
                .SetOutputType(0, &available, 0)
                .context("software decoder SetOutputType NV12")?;
            let current = self.transform.GetOutputCurrentType(0)?;
            let size = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
            self.coded = ((size >> 32) as u32, size as u32);
            self.stride = current
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|value| value as i32)
                .ok()
                .filter(|value| *value > 0)
                .map_or(self.coded.0, |value| value as u32);
            self.source_rect = output_source_rect(&current)?;
            self.width = (self.source_rect.right - self.source_rect.left) as u32;
            self.height = (self.source_rect.bottom - self.source_rect.top) as u32;
            let info = self.transform.GetOutputStreamInfo(0)?;
            let provided = (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0
                | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32;
            self.output_sample = if info.dwFlags & provided != 0 {
                None
            } else {
                // The decoder copies whole macroblock rows: size for the height rounded up to 16.
                let rows = self.coded.1.div_ceil(16) * 16;
                let needed = self.stride as usize * rows as usize * 3 / 2;
                let size = (info.cbSize as usize).max(needed) as u32;
                let alignment = info.cbAlignment.saturating_sub(1).max(15);
                let buffer = MFCreateAlignedMemoryBuffer(size, alignment)?;
                let sample = MFCreateSample()?;
                sample.AddBuffer(&buffer)?;
                Some(sample)
            };
            return Ok(());
        }
        bail!("software decoder offers no NV12 output type")
    }

    /// Converts one decoded NV12 picture to BGRA and copies it into a texture of its own.
    unsafe fn upload(&self, sample: &IMFSample) -> Result<ID3D11Texture2D> {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut data = ptr::null_mut();
        let mut length = 0;
        buffer.Lock(&mut data, None, Some(&mut length))?;
        let needed = self.stride as usize * self.coded.1 as usize * 3 / 2;
        let created = if (length as usize) < needed {
            Err(anyhow::anyhow!(
                "decoded picture has {length} bytes, expected {needed}"
            ))
        } else {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: self.coded.0,
                Height: self.coded.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let nv12 = std::slice::from_raw_parts(data.cast_const(), needed);
            let bgra = nv12_to_bgra(
                nv12,
                self.stride as usize,
                self.coded.0 as usize,
                self.coded.1 as usize,
            );
            let initial = D3D11_SUBRESOURCE_DATA {
                pSysMem: bgra.as_ptr().cast(),
                SysMemPitch: self.coded.0 * 4,
                SysMemSlicePitch: 0,
            };
            let mut texture = None;
            self.device
                .CreateTexture2D(&desc, Some(&initial), Some(&mut texture))
                .context("create the texture for a software-decoded picture")
                .and_then(|()| texture.context("null picture texture"))
        };
        let _ = buffer.Unlock();
        created
    }
}

/// BT.709 limited-range NV12 to BGRA (the colour space the hardware path declares).
fn nv12_to_bgra(nv12: &[u8], stride: usize, width: usize, height: usize) -> Vec<u8> {
    let chroma = &nv12[stride * height..];
    let mut out = vec![255u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let luma = i32::from(nv12[y * stride + x]) - 16;
            let at = (y / 2) * stride + (x / 2) * 2;
            let (u, v) = (i32::from(chroma[at]) - 128, i32::from(chroma[at + 1]) - 128);
            let y298 = 298 * luma + 128;
            let pixel = &mut out[(y * width + x) * 4..][..3];
            pixel[0] = ((y298 + 541 * u) >> 8).clamp(0, 255) as u8;
            pixel[1] = ((y298 - 55 * u - 136 * v) >> 8).clamp(0, 255) as u8;
            pixel[2] = ((y298 + 459 * v) >> 8).clamp(0, 255) as u8;
        }
    }
    out
}

impl DecodeBackend for SoftBackend {
    fn submit(&mut self, access_unit: &[u8], pts_100ns: i64) -> Result<bool> {
        unsafe {
            if self.draining {
                bail!("Cannot submit after drain started");
            }
            if access_unit.is_empty() {
                bail!("Empty access unit");
            }
            // The count outlives a decoder reset, so recoveries keep coming at the same pace.
            static SEEN: AtomicU64 = AtomicU64::new(0);
            let every = std::env::var(DAMAGE_ENV)
                .ok()
                .and_then(|v| v.parse::<u64>().ok());
            let seen = SEEN.fetch_add(1, Ordering::Relaxed) + 1;
            if every.is_some_and(|n| n > 0 && seen.is_multiple_of(n)) {
                bail!("test damage: access unit {seen} refused");
            }
            let size: u32 = access_unit.len().try_into().context("AU larger than u32")?;
            let buffer = MFCreateMemoryBuffer(size)?;
            let mut data = ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            ptr::copy_nonoverlapping(access_unit.as_ptr(), data, access_unit.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(size)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(pts_100ns)?;
            sample.SetSampleDuration(10_000_000 / 60)?;
            match self.transform.ProcessInput(0, &sample, 0) {
                Ok(()) => Ok(true),
                Err(e) if e.code() == MF_E_NOTACCEPTING => Ok(false),
                Err(e) => Err(e).context("software decoder ProcessInput"),
            }
        }
    }

    fn poll(&mut self) -> Result<Option<DecodedFrame>> {
        unsafe {
            for _ in 0..8 {
                // The decoder refuses a buffer that still holds the previous picture.
                if let Some(buffer) = self
                    .output_sample
                    .as_ref()
                    .and_then(|sample| sample.GetBufferByIndex(0).ok())
                {
                    let _ = buffer.SetCurrentLength(0);
                }
                let mut output = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(self.output_sample.clone()),
                    ..Default::default()
                }];
                let mut status = 0;
                let result = self.transform.ProcessOutput(0, &mut output, &mut status);
                let sample = ManuallyDrop::take(&mut output[0].pSample);
                drop(ManuallyDrop::take(&mut output[0].pEvents));
                match result {
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        self.negotiate_output()?;
                        continue;
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                        if self.draining {
                            self.drain_complete = true;
                        }
                        return Ok(None);
                    }
                    Err(e) => {
                        let have = self
                            .output_sample
                            .as_ref()
                            .and_then(|sample| sample.GetBufferByIndex(0).ok())
                            .and_then(|buffer| buffer.GetMaxLength().ok());
                        return Err(e).with_context(|| {
                            format!(
                                "software decoder ProcessOutput (coded {:?}, stride {}, crop {}x{}, buffer {:?})",
                                self.coded, self.stride, self.width, self.height, have
                            )
                        });
                    }
                    Ok(()) => {}
                }
                let Some(sample) = sample else {
                    return Ok(None);
                };
                let pts_100ns = sample.GetSampleTime().context("output timestamp")?;
                let texture = self.upload(&sample)?;
                return Ok(Some(DecodedFrame {
                    codec: Codec::H264,
                    pts_100ns,
                    texture,
                    array_slice: 0,
                    width: self.width,
                    height: self.height,
                    source_rect: self.source_rect,
                    lease: FrameLease::new(sample),
                }));
            }
            Ok(None)
        }
    }

    fn drain(&mut self) -> Result<()> {
        unsafe {
            self.transform
                .ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)
                .context("software decoder drain")?;
        }
        self.draining = true;
        Ok(())
    }

    fn is_drained(&self) -> bool {
        self.draining && self.drain_complete
    }

    fn description(&self) -> &str {
        &self.description
    }
}

impl Drop for SoftBackend {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::MediaRuntime;
    use windows::Win32::Graphics::{
        Direct3D::{D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0},
        Direct3D11::{D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION},
    };

    /// One 128x96 baseline IDR picture (Annex-B, access-unit delimiter, SPS, PPS, slice).
    const IDR_128X96: &[u8] = &[
        0x00, 0x00, 0x00, 0x01, 0x09, 0x10, 0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xc0, 0x0a, 0xdc,
        0x20, 0xdb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10, 0x00, 0x00, 0x03, 0x00, 0x20, 0xf1,
        0x22, 0x78, 0x00, 0x00, 0x00, 0x01, 0x68, 0xce, 0x01, 0x34, 0xb2, 0x00, 0x00, 0x01, 0x65,
        0x88, 0x84, 0x04, 0xbc, 0x98, 0xa0, 0x00, 0x21, 0xbf, 0x19, 0x06, 0x00, 0x24, 0x66, 0xc0,
        0x83, 0xd0, 0x18, 0x4f, 0x08, 0x11, 0x9d, 0xd1, 0xbe, 0x1b, 0xee, 0x00, 0xaf, 0x9e, 0x24,
        0x44, 0xc0, 0x1b, 0xcc, 0x84, 0xb5, 0xbc, 0x65, 0x8a, 0x0c, 0x0f, 0xc0, 0x80, 0xe0, 0x00,
        0xd0, 0x02, 0x1b, 0xbf, 0x3f, 0xb7, 0xc7, 0x6c, 0x37, 0xfc, 0xf0, 0x98, 0xa0, 0x00, 0x6e,
        0x38, 0x01, 0x8d, 0x00, 0x01, 0x01, 0x14, 0x78, 0x54, 0x50, 0x00, 0x10, 0xd4, 0x8d, 0x00,
        0x01, 0x0a, 0x54, 0x38, 0x00, 0x1e, 0x8c, 0x82, 0x61, 0x40, 0x63, 0x80, 0x63, 0x00, 0x00,
        0xfa, 0x84, 0xdf, 0x9e, 0x13, 0x7e, 0x7f, 0x3f, 0xc2, 0x7a, 0x43, 0x67, 0xab, 0xdd, 0xf0,
        0x34, 0xc0, 0x10, 0x48, 0x01, 0x8c, 0x63, 0x1f, 0xbc, 0x28, 0xf1, 0x98, 0x67, 0x03, 0x65,
        0xf4, 0x0f, 0xc0, 0x27, 0x54, 0xc6, 0x65, 0xdb, 0x08, 0x82, 0xf1, 0x40, 0x00, 0x42, 0x7a,
        0x30, 0x00, 0x04, 0x0b, 0xd0, 0x90, 0x00, 0x10, 0xb6, 0x5f, 0xff, 0xb3, 0x14, 0x28, 0x0b,
        0xb8, 0x24, 0x5c, 0xed, 0xdc, 0x5c, 0x31, 0x35, 0xff, 0xff, 0xf0, 0x79, 0x40, 0xe4, 0x30,
        0xab, 0xfb, 0xe0, 0x41, 0x94, 0x96, 0x7f, 0xcc, 0xc1, 0x78, 0xb8, 0xec, 0x7c, 0xcf, 0x1f,
        0xe6, 0x7f, 0xe6, 0x78, 0xe0, 0xc7, 0x0f, 0xe2, 0x70, 0xff, 0x82, 0xc0, 0xa4, 0xf0, 0xc0,
        0xc2, 0x0b, 0x04, 0x80, 0x06, 0x30, 0x07, 0x7e, 0x03, 0x2f, 0x69, 0xda, 0xda, 0x87, 0x09,
        0xfd, 0x34, 0xf6, 0x13, 0x0e, 0x6d, 0xdf, 0xfd, 0xa9, 0xf0, 0xf0, 0xf9, 0xde, 0x11, 0xab,
        0xc6, 0x66, 0x15, 0x17, 0xd5, 0x30, 0xbd, 0x3d, 0x3e, 0x1f, 0xfe, 0xfb, 0x05, 0xc0, 0xa8,
        0x23, 0xf0, 0xa9, 0x3a, 0x5b, 0x58, 0xf0, 0x89, 0xb4, 0x11, 0x33, 0x2e, 0x7d, 0xe7, 0xd1,
        0x0c, 0x12, 0x8a, 0x3a, 0xe9, 0x4f, 0xff, 0x61, 0xe0, 0x55, 0x37, 0xff, 0xff, 0xa6, 0x44,
        0xc1, 0x8d, 0x3d, 0x3d, 0x3f, 0xfa, 0xb7, 0x8f, 0x60, 0xb0, 0x15, 0x63, 0x01, 0xbd, 0x3c,
        0xf5, 0x04, 0xa2, 0x30, 0x84, 0x88, 0xe1, 0x5c, 0xbf, 0x0a, 0xe5, 0xf4, 0xc1, 0x5c, 0x73,
        0x05, 0x04, 0xff, 0xfc, 0x43, 0x0f, 0xf8, 0x41, 0x3f, 0xe1, 0xd8, 0xba, 0xd5, 0x56, 0xa0,
        0x70, 0x30, 0xa0, 0x70, 0x06, 0x1b, 0xf5, 0x51, 0x96, 0xd0, 0x48, 0x48, 0xe0, 0x74, 0x6b,
        0xfa, 0xa8, 0xca, 0x07, 0x1f, 0x02, 0x51, 0x61, 0x80, 0x01, 0x01, 0xaf, 0xdf, 0x58, 0xbc,
        0x1c, 0x17, 0xc0, 0x7c, 0x08, 0x0b, 0x86, 0xef, 0xe3, 0x28, 0x0d, 0x0c, 0x9c, 0x18, 0x00,
        0x11, 0x1e, 0x23, 0x2f, 0xf7, 0x7f, 0xf8, 0x06, 0x01, 0xc1, 0x6d, 0xef, 0x08, 0x2f, 0xc8,
        0x18, 0x02, 0xfb, 0xfb, 0xb8, 0xac, 0xd8, 0x19, 0xe0, 0x22, 0x84, 0x6e, 0xbb, 0xf6, 0x06,
        0xf0, 0xff, 0x05, 0x77, 0xf0, 0xca, 0xe1, 0x80, 0xbc, 0xea, 0xbf, 0xeb, 0xff, 0xf1, 0xbd,
        0xeb, 0x72, 0x5b, 0xf0, 0x30, 0xe0, 0x40, 0x60, 0xd1, 0xdb, 0x10, 0x3b, 0x89, 0x3a, 0x7f,
        0x7f, 0xae, 0x7c, 0x26, 0xa2, 0x68, 0x36, 0x45, 0xcd, 0x78, 0x32, 0xe1, 0x80, 0x02, 0x6d,
        0xb7, 0x2f, 0x21, 0x91, 0xc0, 0xb8, 0xf0, 0x11, 0x56, 0x1a, 0x37, 0x0d, 0xb2, 0xd0, 0x0c,
        0x2c, 0x02, 0x03, 0x00, 0x3c, 0x04, 0x07, 0x87, 0xa3, 0xc3, 0xd5, 0x3d, 0x83, 0xc3, 0xd0,
        0x78, 0x3d, 0x8b, 0xec, 0x37, 0xf8, 0xfe, 0x1f, 0x41, 0xb7, 0x85, 0x1f, 0x77, 0xc0, 0x50,
        0x00, 0x88, 0x04, 0x1d, 0x62, 0x7b, 0x89, 0x3a, 0x24, 0xee, 0x16, 0x50, 0x16, 0x4f, 0x05,
        0x47, 0xed, 0x9f, 0x7f, 0xc0, 0xe0, 0x00, 0x62, 0x80, 0x14, 0x16, 0x04, 0x07, 0x10, 0x16,
        0x83, 0x88, 0x05, 0xbd, 0x7c, 0x6a, 0x30, 0xef, 0x86, 0x85, 0x01, 0xc0, 0x0d, 0x0b, 0xe0,
        0xe8, 0x5a, 0x3a, 0x0b, 0x71, 0xae, 0x37, 0x20, 0x1a, 0x60, 0xc2, 0x40, 0x42, 0x1a, 0x24,
        0x3a, 0xa7, 0x81, 0x8e, 0x62, 0xce, 0x74, 0x09, 0x85, 0x8a, 0x64, 0x02, 0x83, 0x84, 0xc2,
        0xfc, 0x7f, 0xfc, 0x03, 0xf8, 0x2b, 0xe3, 0xde, 0xc1, 0x93, 0x84, 0x86, 0x4d, 0x1f, 0x7c,
        0xe8, 0x93, 0xbc,
    ];

    /// The conversion keeps the video levels: studio black and white map to 0 and 255, and a red
    /// chroma shifts only the red channel up.
    #[test]
    fn nv12_conversion_uses_studio_range_bt709() {
        // 2x2 picture, stride 2: four luma samples then one U/V pair.
        let mut picture = vec![16, 235, 16, 235];
        picture.extend_from_slice(&[128, 128]);
        let out = nv12_to_bgra(&picture, 2, 2, 2);
        assert_eq!(&out[0..4], &[0, 0, 0, 255]);
        assert_eq!(&out[4..8], &[255, 255, 255, 255]);
        let mut red = vec![81; 4];
        red.extend_from_slice(&[90, 240]);
        let out = nv12_to_bgra(&red, 2, 2, 2);
        assert!(
            out[2] > 200 && out[0] < 60 && out[1] < 60,
            "got {:?}",
            &out[0..4]
        );
    }

    /// The software path turns an access unit into a BGRA texture the presenter can use, on a
    /// machine with no hardware decoder (a WARP device).
    #[test]
    fn a_software_decoded_picture_arrives_as_a_bgra_texture() -> Result<()> {
        let _runtime = MediaRuntime::new()?;
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                windows::Win32::Foundation::HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
        }
        let device = device.context("WARP device")?;
        let mut decoder = SoftBackend::new(&device, 128, 96)?;
        assert!(decoder.submit(IDR_128X96, 1)?);
        decoder.drain()?;
        let mut frame = None;
        for _ in 0..200 {
            if let Some(next) = decoder.poll()? {
                frame = Some(next);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let frame = frame.context("no picture came out of the software decoder")?;
        assert_eq!((frame.width, frame.height), (128, 96));
        assert_eq!(frame.pts_100ns, 1);
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { frame.texture.GetDesc(&mut desc) };
        assert_eq!(desc.Format, DXGI_FORMAT_B8G8R8A8_UNORM);
        assert!(desc.Width >= 128 && desc.Height >= 96);
        Ok(())
    }
}
