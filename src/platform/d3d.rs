//! The D3D11 device and one flip-model swap chain per wallpaper window.

use std::ffi::CStr;

use windows::Win32::Foundation::{E_INVALIDARG, HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
    ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC,
    D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING,
    D3D11_VIEWPORT, D3D11CreateDevice, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11DeviceContext1,
    ID3D11Multithread, ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DRIVER_INTERNAL_ERROR,
    DXGI_ERROR_INVALID_CALL, DXGI_MWA_NO_ALT_ENTER, DXGI_MWA_NO_WINDOW_CHANGES, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::core::{HRESULT, Interface, PCSTR, s};

use crate::fit::Placement;
use crate::geom::{Rect, Size};
use crate::platform::window::WindowHandle;

/// The one D3D11 device the render thread draws with.
pub struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext1,
}

impl Gpu {
    pub fn create() -> Result<Gpu, windows::core::Error> {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let device = device.ok_or_else(windows::core::Error::empty)?;
        let context: ID3D11DeviceContext1 = context.ok_or_else(windows::core::Error::empty)?.cast()?;
        // Media Foundation (Task 11) uses the device from its own threads.
        let _ = unsafe { device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true) };
        Ok(Gpu { device, context })
    }

    /// The device, for Media Foundation's DXGI device manager.
    pub(super) fn device(&self) -> &ID3D11Device {
        &self.device
    }

    /// A BGRA8 render target that is not on screen, for tests that read frames back.
    pub fn create_offscreen(&self, size: Size) -> windows::core::Result<BackBuffer> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.width.max(1),
            Height: size.height.max(1),
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut texture = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut texture))? };
        Ok(BackBuffer { texture: texture.ok_or_else(windows::core::Error::empty)? })
    }

    /// Copies `target` through a staging texture and returns its BGRA8 pixels, `width * 4`
    /// bytes per row, top row first.
    pub fn read_back(&self, target: &BackBuffer) -> windows::core::Result<Vec<u8>> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { target.texture.GetDesc(&mut desc) };
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.MiscFlags = 0;
        let mut staging = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut staging))? };
        let staging = staging.ok_or_else(windows::core::Error::empty)?;
        let row = desc.Width as usize * 4;
        let mut pixels = Vec::with_capacity(row * desc.Height as usize);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context.CopyResource(&staging, &target.texture);
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for y in 0..desc.Height as usize {
                // SAFETY: the mapped texture has `Height` rows of `RowPitch >= Width * 4` bytes.
                let src = std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize), row);
                pixels.extend_from_slice(src);
            }
            self.context.Unmap(&staging, 0);
        }
        Ok(pixels)
    }

    /// Clears `target` to `color` (RGB bytes).
    pub fn clear(&self, target: &BackBuffer, color: [u8; 3]) -> windows::core::Result<()> {
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        unsafe { self.device.CreateRenderTargetView(&target.texture, None, Some(&mut rtv))? };
        let rtv = rtv.ok_or_else(windows::core::Error::empty)?;
        unsafe { self.context.ClearRenderTargetView(&rtv, &rgba(color)) };
        Ok(())
    }

    /// Clears `target` to `bg` and fills `bar` with `bar_color` (RGB bytes).
    pub fn draw_pattern(&self, target: &BackBuffer, bg: [u8; 3], bar: Rect, bar_color: [u8; 3]) {
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        if let Err(e) = unsafe { self.device.CreateRenderTargetView(&target.texture, None, Some(&mut rtv)) } {
            crate::diag!("CreateRenderTargetView failed: {e}");
            return;
        }
        let Some(rtv) = rtv else { return };
        let bar = RECT { left: bar.left, top: bar.top, right: bar.right, bottom: bar.bottom };
        unsafe {
            self.context.ClearRenderTargetView(&rtv, &rgba(bg));
            self.context.ClearView(&rtv, &rgba(bar_color), Some(&[bar]));
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // Destroy released swap chains now, so a new one can be created on the same window.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
    }
}

fn rgba(c: [u8; 3]) -> [f32; 4] {
    [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0, 1.0]
}

/// A swap chain on one wallpaper window.
pub struct Surface {
    swap_chain: IDXGISwapChain1,
    size: Size,
}

/// The swap chain's current back buffer (or an offscreen target). Drop it before `Surface::resize`.
pub struct BackBuffer {
    texture: ID3D11Texture2D,
}

impl BackBuffer {
    /// The texture, for `TransferVideoFrame`.
    pub(super) fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }
}

impl Surface {
    pub fn new(gpu: &Gpu, hwnd: WindowHandle, size: Size) -> windows::core::Result<Surface> {
        let size = Size { width: size.width.max(1), height: size.height.max(1) };
        let factory: IDXGIFactory2 = unsafe { gpu.device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()? };
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.width,
            Height: size.height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        let swap_chain = unsafe { factory.CreateSwapChainForHwnd(&gpu.device, hwnd.hwnd(), &desc, None, None)? };
        unsafe { factory.MakeWindowAssociation(hwnd.hwnd(), DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES)? };
        Ok(Surface { swap_chain, size })
    }

    /// Resizes the buffers. No `BackBuffer` of this surface may be alive.
    pub fn resize(&mut self, gpu: &Gpu, size: Size) -> windows::core::Result<()> {
        let size = Size { width: size.width.max(1), height: size.height.max(1) };
        unsafe {
            gpu.context.ClearState();
            gpu.context.Flush();
            self.swap_chain.ResizeBuffers(0, size.width, size.height, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
        }
        self.size = size;
        Ok(())
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn back_buffer(&self) -> windows::core::Result<BackBuffer> {
        Ok(BackBuffer { texture: unsafe { self.swap_chain.GetBuffer(0)? } })
    }

    /// Presents without waiting for vblank, so a 60 Hz monitor never stalls the thread that
    /// also feeds a 120 Hz one. Windowed flip mode does not tear: DWM shows the newest frame.
    pub fn present(&self) -> Result<(), PresentError> {
        let hr = unsafe { self.swap_chain.Present(0, DXGI_PRESENT(0)) };
        if hr.is_ok() { Ok(()) } else { Err(classify_present_error(hr)) }
    }
}

/// A BGRA8 texture that is both a render target (for `TransferVideoFrame`) and a shader input
/// (for `Blitter::draw_frame`): one video frame, converted once and drawn on every monitor.
pub struct FrameTexture {
    target: BackBuffer,
    view: ID3D11ShaderResourceView,
    size: Size,
}

impl FrameTexture {
    pub fn new(gpu: &Gpu, size: Size) -> windows::core::Result<FrameTexture> {
        let size = Size { width: size.width.max(1), height: size.height.max(1) };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.width,
            Height: size.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut texture = None;
        let mut view = None;
        unsafe {
            gpu.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.as_ref().ok_or_else(windows::core::Error::empty)?;
            gpu.device.CreateShaderResourceView(texture, None, Some(&mut view))?;
        }
        let empty = windows::core::Error::empty;
        Ok(FrameTexture {
            target: BackBuffer { texture: texture.ok_or_else(empty)? },
            view: view.ok_or_else(empty)?,
            size,
        })
    }

    /// The texture as a render target.
    pub fn target(&self) -> &BackBuffer {
        &self.target
    }

    pub fn size(&self) -> Size {
        self.size
    }
}

const BLIT_HLSL: &str = include_str!("../render/blit.hlsl");

/// Draws one RGBA frame, uploaded once, onto any number of back buffers, each with its own
/// placement. One `Blitter` (one texture) serves every monitor.
pub struct Blitter {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    src_rect: ID3D11Buffer,
    /// Recreated only when the frame size changes.
    texture: Option<(ID3D11Texture2D, ID3D11ShaderResourceView, Size)>,
}

impl Blitter {
    pub fn new(gpu: &Gpu) -> windows::core::Result<Blitter> {
        let vs_code = compile(c"vs_main", c"vs_4_0")?;
        let ps_code = compile(c"ps_main", c"ps_4_0")?;
        let mut vs = None;
        let mut ps = None;
        let mut sampler = None;
        let mut src_rect = None;
        let sampler_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let buffer_desc = D3D11_BUFFER_DESC {
            ByteWidth: 16,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        unsafe {
            gpu.device.CreateVertexShader(blob_bytes(&vs_code), None, Some(&mut vs))?;
            gpu.device.CreatePixelShader(blob_bytes(&ps_code), None, Some(&mut ps))?;
            gpu.device.CreateSamplerState(&sampler_desc, Some(&mut sampler))?;
            gpu.device.CreateBuffer(&buffer_desc, None, Some(&mut src_rect))?;
        }
        let empty = windows::core::Error::empty;
        Ok(Blitter {
            vs: vs.ok_or_else(empty)?,
            ps: ps.ok_or_else(empty)?,
            sampler: sampler.ok_or_else(empty)?,
            src_rect: src_rect.ok_or_else(empty)?,
            texture: None,
        })
    }

    /// Copies an RGBA8 frame (`size.width * 4` bytes per row, tightly packed) into the texture.
    pub fn upload(&mut self, gpu: &Gpu, size: Size, rgba: &[u8]) -> windows::core::Result<()> {
        let needed = size.width as usize * size.height as usize * 4;
        if size.width == 0 || size.height == 0 || rgba.len() < needed {
            return Err(windows::core::Error::from_hresult(E_INVALIDARG));
        }
        if self.texture.as_ref().is_none_or(|(_, _, s)| *s != size) {
            self.texture = None;
            let desc = D3D11_TEXTURE2D_DESC {
                Width: size.width,
                Height: size.height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let mut texture = None;
            let mut view = None;
            unsafe {
                gpu.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
                let texture = texture.as_ref().ok_or_else(windows::core::Error::empty)?;
                gpu.device.CreateShaderResourceView(texture, None, Some(&mut view))?;
            }
            let empty = windows::core::Error::empty;
            self.texture = Some((texture.ok_or_else(empty)?, view.ok_or_else(empty)?, size));
        }
        let Some((texture, _, _)) = &self.texture else { return Err(windows::core::Error::empty()) };
        unsafe { gpu.context.UpdateSubresource(texture, 0, None, rgba.as_ptr().cast(), size.width * 4, 0) };
        Ok(())
    }

    /// Clears `target` to black and draws the uploaded frame into `placement.dst`, showing
    /// `placement.src` of it. Transparent pixels come out black.
    pub fn draw(&self, gpu: &Gpu, target: &BackBuffer, target_size: Size, placement: &Placement) -> windows::core::Result<()> {
        let Some((_, view, _)) = &self.texture else { return Err(windows::core::Error::empty()) };
        self.draw_view(gpu, view, target, target_size, placement)
    }

    /// Like `draw`, from a `FrameTexture` instead of the uploaded frame.
    pub fn draw_frame(
        &self,
        gpu: &Gpu,
        frame: &FrameTexture,
        target: &BackBuffer,
        target_size: Size,
        placement: &Placement,
    ) -> windows::core::Result<()> {
        self.draw_view(gpu, &frame.view, target, target_size, placement)
    }

    fn draw_view(
        &self,
        gpu: &Gpu,
        view: &ID3D11ShaderResourceView,
        target: &BackBuffer,
        target_size: Size,
        placement: &Placement,
    ) -> windows::core::Result<()> {
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        unsafe { gpu.device.CreateRenderTargetView(&target.texture, None, Some(&mut rtv))? };
        let src = placement.src;
        let src_rect = [src.left, src.top, src.right - src.left, src.bottom - src.top];
        let dst = placement.dst;
        let viewport = D3D11_VIEWPORT {
            TopLeftX: dst.left as f32,
            TopLeftY: dst.top as f32,
            Width: dst.width() as f32,
            Height: dst.height() as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let ctx = &gpu.context;
        unsafe {
            let rtv_ref = rtv.as_ref().ok_or_else(windows::core::Error::empty)?;
            ctx.ClearRenderTargetView(rtv_ref, &[0.0, 0.0, 0.0, 1.0]);
            let outside = dst.right <= 0
                || dst.bottom <= 0
                || dst.left >= target_size.width as i32
                || dst.top >= target_size.height as i32;
            if dst.is_empty() || outside {
                return Ok(());
            }
            ctx.OMSetRenderTargets(Some(&[rtv.clone()]), None);
            ctx.RSSetViewports(Some(&[viewport]));
            ctx.UpdateSubresource(&self.src_rect, 0, None, src_rect.as_ptr().cast(), 0, 0);
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.src_rect.clone())]));
            ctx.PSSetShader(&self.ps, None);
            ctx.PSSetShaderResources(0, Some(&[Some(view.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.Draw(3, 0);
            // Let go of the back buffer, so the swap chain can be resized later, and of the
            // source, so the next video frame can be written into it.
            ctx.OMSetRenderTargets(None, None);
            ctx.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
    }
}

/// Compiles one entry point of `blit.hlsl` with `d3dcompiler_47.dll`, which ships with Windows.
fn compile(entry: &CStr, target: &CStr) -> windows::core::Result<ID3DBlob> {
    let mut code = None;
    let mut errors = None;
    let result = unsafe {
        D3DCompile(
            BLIT_HLSL.as_ptr().cast(),
            BLIT_HLSL.len(),
            s!("blit.hlsl"),
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            PCSTR(target.as_ptr().cast()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = result {
        if let Some(errors) = &errors {
            crate::diag!("blit.hlsl: {}", String::from_utf8_lossy(blob_bytes(errors)));
        }
        return Err(e);
    }
    code.ok_or_else(windows::core::Error::empty)
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()) }
}

/// Why a present (or a call on the swap chain) failed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PresentError {
    /// The GPU device is gone (driver reset, sleep/resume): recreate the device and every surface.
    DeviceLost,
    /// The window under this swap chain is gone.
    SurfaceGone,
    Other(HRESULT),
}

pub fn classify_present_error(hr: HRESULT) -> PresentError {
    match hr {
        DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET | DXGI_ERROR_DEVICE_HUNG
        | DXGI_ERROR_DRIVER_INTERNAL_ERROR => PresentError::DeviceLost,
        DXGI_ERROR_INVALID_CALL => PresentError::SurfaceGone,
        _ => PresentError::Other(hr),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::E_FAIL;

    #[test]
    fn device_loss_codes_trigger_recreate() {
        for hr in [DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DRIVER_INTERNAL_ERROR] {
            assert_eq!(classify_present_error(hr), PresentError::DeviceLost);
        }
    }

    #[test]
    fn invalid_call_means_surface_gone() {
        assert_eq!(classify_present_error(DXGI_ERROR_INVALID_CALL), PresentError::SurfaceGone);
    }

    #[test]
    fn other_errors_pass_through() {
        assert_eq!(classify_present_error(E_FAIL), PresentError::Other(E_FAIL));
    }
}
