//! Direct3D 11: NV12 -> RGB y presentacion sin esperar VSync.
use super::nvdec::Decoder;
use crate::view::Rect;
use windows::core::{s, Interface, Result, PCSTR};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{Fxc::D3DCompile, ID3DBlob, D3D_DRIVER_TYPE_UNKNOWN, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{Common::*, *};

const HLSL: &str = r#"
Texture2D<float> Y : register(t0);
Texture2D<float2> C : register(t1);
SamplerState S : register(s0);
struct V { float4 p : SV_Position; float2 t : TEXCOORD0; };
V vs(uint i : SV_VertexID) {
    V o; o.t = float2((i << 1) & 2, i & 2);
    o.p = float4(o.t * float2(2, -2) + float2(-1, 1), 0, 1); return o;
}
float4 ps(V v) : SV_Target {                       // BT.709, rango limitado
    float y = (Y.Sample(S, v.t) * 255 - 16) / 219;
    float2 c = (C.Sample(S, v.t) * 255 - 128) / 224;
    return float4(y + 1.5748 * c.y, y - 0.18732 * c.x - 0.46812 * c.y, y + 1.8556 * c.x, 1);
}"#;

pub struct Renderer {
    dev: ID3D11Device, ctx: ID3D11DeviceContext, swap: IDXGISwapChain1, rtv: Option<ID3D11RenderTargetView>,
    vs: ID3D11VertexShader, ps: ID3D11PixelShader, sampler: ID3D11SamplerState,
    srv: [Option<ID3D11ShaderResourceView>; 2], flags: DXGI_SWAP_CHAIN_FLAG, tearing: bool,
    pub win: (u32, u32), pub video: (u32, u32),
}

/// La GPU NVIDIA, aunque el monitor este conectado a la integrada.
pub fn nvidia_adapter() -> Option<(IDXGIFactory5, IDXGIAdapter1)> {
    unsafe {
        let f: IDXGIFactory5 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        (0..).map_while(|i| f.EnumAdapters1(i).ok())
            .find(|a| a.GetDesc1().is_ok_and(|d| d.VendorId == 0x10de)).map(|a| (f, a))
    }
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<ID3DBlob> {
    let (mut code, mut err) = (None, None);
    unsafe {
        D3DCompile(HLSL.as_ptr().cast(), HLSL.len(), None, None, None, entry, target, 0, 0, &mut code, Some(&mut err))?;
    }
    Ok(code.unwrap())
}
fn bytes(b: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast(), b.GetBufferSize()) }
}

impl Renderer {
    pub fn new(hwnd: HWND, factory: &IDXGIFactory5, adapter: &IDXGIAdapter1, win: (u32, u32)) -> Result<Self> {
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.unwrap(), ctx.unwrap());
            let mut allow = windows::core::BOOL(0);
            let _ = factory.CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING, (&mut allow as *mut windows::core::BOOL).cast(), 4);
            let tearing = allow.as_bool();
            let flags = if tearing { DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING } else { DXGI_SWAP_CHAIN_FLAG(0) };
            let swap = factory.CreateSwapChainForHwnd(&dev, hwnd, &DXGI_SWAP_CHAIN_DESC1 {
                Width: win.0.max(1), Height: win.1.max(1), Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, Scaling: DXGI_SCALING_NONE,
                Flags: flags.0 as u32, ..Default::default()
            }, None, None)?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            dev.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1)?;
            let (v, p) = (compile(s!("vs"), s!("vs_5_0"))?, compile(s!("ps"), s!("ps_5_0"))?);
            let (mut vs, mut ps, mut sampler) = (None, None, None);
            dev.CreateVertexShader(bytes(&v), None, Some(&mut vs))?;
            dev.CreatePixelShader(bytes(&p), None, Some(&mut ps))?;
            dev.CreateSamplerState(&D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP, AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX, ..Default::default()
            }, Some(&mut sampler))?;
            Ok(Renderer { dev, ctx, swap, rtv: None, vs: vs.unwrap(), ps: ps.unwrap(), sampler: sampler.unwrap(),
                srv: [None, None], flags, tearing, win, video: (0, 0) })
        }
    }

    /// Crea las texturas del tamano del video y las entrega al decodificador.
    pub fn set_video(&mut self, size: (u32, u32), dec: &mut Decoder) -> std::result::Result<(), String> {
        dec.clear_targets();
        let mut make = |i: usize, w: u32, h: u32, f: DXGI_FORMAT| -> Result<ID3D11Texture2D> {
            unsafe {
                let mut t = None;
                self.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
                    Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: f,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default()
                }, None, Some(&mut t))?;
                let t = t.unwrap();
                self.srv[i] = None;
                self.dev.CreateShaderResourceView(&t, None, Some(&mut self.srv[i]))?;
                Ok(t)
            }
        };
        let y = make(0, size.0, size.1, DXGI_FORMAT_R8_UNORM).map_err(|e| e.to_string())?;
        let c = make(1, size.0 / 2, size.1 / 2, DXGI_FORMAT_R8G8_UNORM).map_err(|e| e.to_string())?;
        dec.set_targets(&[y, c])?;
        self.video = size;
        Ok(())
    }

    pub fn resize(&mut self, win: (u32, u32)) -> Result<()> {
        if win == self.win || win.0 == 0 || win.1 == 0 { return Ok(()); }
        self.rtv = None;
        unsafe {
            self.ctx.ClearState();
            self.swap.ResizeBuffers(0, win.0, win.1, DXGI_FORMAT_UNKNOWN, self.flags)?;
        }
        self.win = win;
        Ok(())
    }

    pub fn present(&mut self, r: Rect) -> Result<()> {
        unsafe {
            if self.rtv.is_none() {
                let b: ID3D11Texture2D = self.swap.GetBuffer(0)?;
                self.dev.CreateRenderTargetView(&b, None, Some(&mut self.rtv))?;
            }
            let c = &self.ctx;
            c.ClearRenderTargetView(self.rtv.as_ref().unwrap(), &[0., 0., 0., 1.]);
            if self.video.0 > 0 {
                c.OMSetRenderTargets(Some(&[self.rtv.clone()]), None);
                c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: r.x, TopLeftY: r.y, Width: r.w, Height: r.h, MinDepth: 0., MaxDepth: 1. }]));
                c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                c.VSSetShader(&self.vs, None);
                c.PSSetShader(&self.ps, None);
                c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
                c.PSSetShaderResources(0, Some(&self.srv));
                c.Draw(3, 0);
                c.PSSetShaderResources(0, Some(&[None, None]));
            }
            self.swap.Present(0, if self.tearing { DXGI_PRESENT_ALLOW_TEARING } else { DXGI_PRESENT(0) }).ok()
        }
    }
}
