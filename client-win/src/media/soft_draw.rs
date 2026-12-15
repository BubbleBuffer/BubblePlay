//! Drawing for software-decoded pictures (the `soft-decode` test build only).
//!
//! The test VMs' display adapter has no `ID3D11VideoDevice`, so the video processor that draws
//! hardware-decoded NV12 pictures cannot run there. A software-decoded picture is already
//! converted to a BGRA texture ([`super::soft`]); this paints it into the render target with a
//! plain textured triangle, in the same letterboxed rectangle and cropped source the video
//! processor uses, so placement (and with it the pointer mapping) is the same.

use super::{backend::DecodedFrame, layout::letterbox};
use crate::surface::Rect;
use anyhow::{Context, Result};
use windows::{
    core::{s, BOOL},
    Win32::Graphics::{
        Direct3D::{Fxc::D3DCompile, ID3DBlob, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST},
        Direct3D11::*,
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
};

const SHADER: &str = "
cbuffer Source : register(b0) { float4 uv; };
struct Vertex { float4 position : SV_Position; float2 texcoord : TEXCOORD0; };
Vertex vs(uint id : SV_VertexID) {
    float2 q = float2((id << 1) & 2, id & 2);
    Vertex v;
    v.position = float4(q * float2(2, -2) + float2(-1, 1), 0, 1);
    v.texcoord = uv.xy + q * uv.zw;
    return v;
}
Texture2D picture : register(t0);
SamplerState linear_clamp : register(s0);
float4 ps(Vertex v) : SV_Target { return picture.Sample(linear_clamp, v.texcoord); }
";

/// A software-decoded frame is the only kind of frame that arrives as BGRA.
pub(super) fn is_soft_frame(frame: &DecodedFrame) -> bool {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { frame.texture.GetDesc(&mut desc) };
    desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM
}

pub(super) struct Painter {
    device: ID3D11Device,
    vertex_shader: ID3D11VertexShader,
    pixel_shader: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    rasterizer: ID3D11RasterizerState,
}

fn compile(entry: windows::core::PCSTR, target: windows::core::PCSTR) -> Result<ID3DBlob> {
    let mut code = None;
    let mut errors = None;
    unsafe {
        let compiled = D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            s!("soft_draw"),
            None,
            None::<&windows::Win32::Graphics::Direct3D::ID3DInclude>,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        );
        if let Err(error) = compiled {
            let detail = errors
                .map(|blob: ID3DBlob| {
                    let bytes = std::slice::from_raw_parts(
                        blob.GetBufferPointer().cast::<u8>(),
                        blob.GetBufferSize(),
                    );
                    String::from_utf8_lossy(bytes).into_owned()
                })
                .unwrap_or_default();
            return Err(anyhow::Error::from(error).context(format!("shader compile: {detail}")));
        }
    }
    code.context("shader compiler returned no code")
}

fn bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
    }
}

impl Painter {
    pub(super) fn new(device: &ID3D11Device) -> Result<Self> {
        unsafe {
            let vs_code = compile(s!("vs"), s!("vs_4_0"))?;
            let ps_code = compile(s!("ps"), s!("ps_4_0"))?;
            let mut vertex_shader = None;
            device.CreateVertexShader(
                bytes(&vs_code),
                None::<&ID3D11ClassLinkage>,
                Some(&mut vertex_shader),
            )?;
            let mut pixel_shader = None;
            device.CreatePixelShader(
                bytes(&ps_code),
                None::<&ID3D11ClassLinkage>,
                Some(&mut pixel_shader),
            )?;
            let sampler_desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&sampler_desc, Some(&mut sampler))?;
            let raster_desc = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: BOOL(1),
                ..Default::default()
            };
            let mut rasterizer = None;
            device.CreateRasterizerState(&raster_desc, Some(&mut rasterizer))?;
            Ok(Self {
                device: device.clone(),
                vertex_shader: vertex_shader.context("no vertex shader")?,
                pixel_shader: pixel_shader.context("no pixel shader")?,
                sampler: sampler.context("no sampler")?,
                rasterizer: rasterizer.context("no rasterizer state")?,
            })
        }
    }

    /// Paints the frame's visible part into the letterboxed rectangle of the viewport.
    pub(super) fn draw(
        &mut self,
        ctx: &ID3D11DeviceContext,
        rtv: &ID3D11RenderTargetView,
        viewport: Rect,
        frame: &DecodedFrame,
    ) -> Result<()> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            frame.texture.GetDesc(&mut desc);
            let source = frame.source_rect;
            let (tw, th) = (desc.Width as f32, desc.Height as f32);
            let uv = [
                source.left as f32 / tw,
                source.top as f32 / th,
                (source.right - source.left) as f32 / tw,
                (source.bottom - source.top) as f32 / th,
            ];
            let constants = D3D11_BUFFER_DESC {
                ByteWidth: 16,
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let initial = D3D11_SUBRESOURCE_DATA {
                pSysMem: uv.as_ptr().cast(),
                ..Default::default()
            };
            let mut buffer = None;
            self.device
                .CreateBuffer(&constants, Some(&initial), Some(&mut buffer))?;
            let mut view = None;
            self.device
                .CreateShaderResourceView(&frame.texture, None, Some(&mut view))?;
            let dest = letterbox(frame.width, frame.height, viewport);
            ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None::<&ID3D11DepthStencilView>);
            ctx.OMSetBlendState(None::<&ID3D11BlendState>, None, 0xffff_ffff);
            ctx.OMSetDepthStencilState(None::<&ID3D11DepthStencilState>, 0);
            ctx.RSSetState(&self.rasterizer);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: dest.left as f32,
                TopLeftY: dest.top as f32,
                Width: (dest.right - dest.left) as f32,
                Height: (dest.bottom - dest.top) as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            ctx.IASetInputLayout(None::<&ID3D11InputLayout>);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vertex_shader, None);
            ctx.VSSetConstantBuffers(0, Some(&[buffer]));
            ctx.PSSetShader(&self.pixel_shader, None);
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.PSSetShaderResources(0, Some(&[view]));
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
    }
}
