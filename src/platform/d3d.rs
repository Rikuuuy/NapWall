//! The D3D11 device and one flip-model swap chain per wallpaper window.

use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
    ID3D11Device, ID3D11DeviceContext, ID3D11DeviceContext1, ID3D11Multithread, ID3D11RenderTargetView,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DRIVER_INTERNAL_ERROR,
    DXGI_ERROR_INVALID_CALL, DXGI_MWA_NO_ALT_ENTER, DXGI_MWA_NO_WINDOW_CHANGES, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::core::{HRESULT, Interface};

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

/// The swap chain's current back buffer. Drop it before `Surface::resize`.
pub struct BackBuffer {
    texture: ID3D11Texture2D,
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
