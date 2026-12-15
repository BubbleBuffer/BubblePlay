//! What a missing-decoder error says about itself, for the log and the dialog.

use super::mf::NoHardwareVideoDecoder;
use anyhow::Result;
use windows::{
    core::Interface,
    Win32::Graphics::{Direct3D11::ID3D11Device, Dxgi::IDXGIDevice},
};

impl NoHardwareVideoDecoder {
    /// Which of the two decoder checks failed: the driver's NV12 decode profile (checked
    /// first) or an installed D3D11-aware decoder MFT.
    pub fn failed_check(&self) -> &'static str {
        if self.reason.contains("decode profile") {
            "driver NV12 decode profile"
        } else {
            "D3D11-aware decoder MFT"
        }
    }
}

/// The name of the graphics adapter a D3D11 device runs on, for diagnostics.
pub fn adapter_name(device: &ID3D11Device) -> String {
    let name = || -> Result<String> {
        let dxgi: IDXGIDevice = device.cast()?;
        let desc = unsafe { dxgi.GetAdapter()?.GetDesc()? };
        let end = desc
            .Description
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(desc.Description.len());
        Ok(String::from_utf16_lossy(&desc.Description[..end]))
    };
    name().unwrap_or_else(|error| format!("unknown adapter ({error})"))
}
