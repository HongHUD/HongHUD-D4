//! WGC frame pool, GPU crop and readback. Callers create their own capture
//! item. The product only supplies the foreground Diablo IV window.
use super::{readback, CaptureStatus};
use windows::core::{Error, Interface};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};

pub(super) struct FramePool {
    detector: Option<super::whispers::Detector>,
    pub(super) whispers: Option<super::whispers::Bounds>,
    trace_frames: bool,
    pub(super) source_time: Option<i64>,
    pub(super) device: ID3D11Device,
    pub(super) ctx: ID3D11DeviceContext,
    winrt_device: IDirect3DDevice,
    _item: GraphicsCaptureItem,
    frame_pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    staging: Option<((usize, usize), ID3D11Texture2D)>,
    width: usize,
    height: usize,
}

impl FramePool {
    pub(super) fn create(item: GraphicsCaptureItem) -> windows::core::Result<Self> {
        unsafe {
            let mut device = None;
            let mut ctx = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
            let device = device.ok_or_else(|| Error::new(E_FAIL, "Missing D3D11 device"))?;
            let ctx = ctx.ok_or_else(|| Error::new(E_FAIL, "Missing D3D11 context"))?;
            let dxgi_dev: IDXGIDevice = device.cast()?;
            let inspectable = CreateDirect3D11DeviceFromDXGIDevice(&dxgi_dev)?;
            let winrt_device: IDirect3DDevice = inspectable.cast()?;

            let size = item.Size()?;
            if size.Width <= 0 || size.Height <= 0 {
                return Err(Error::new(E_FAIL, "Capture window has no drawable area"));
            }

            let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &winrt_device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            )?;
            let session = frame_pool.CreateCaptureSession(&item)?;
            let _ = session.SetIsCursorCaptureEnabled(false);
            let _ = session.SetIsBorderRequired(false);
            session.StartCapture()?;

            Ok(Self {
                detector: super::whispers::Detector::new(&device)
                    .map_err(|error| {
                        crate::telemetry::event(
                            crate::telemetry::Level::Warn,
                            "world_map_gpu",
                            format_args!("{error}"),
                        );
                    })
                    .ok(),
                whispers: None,
                trace_frames: std::env::var_os("D4_AFFIX_TRACE").is_some(),
                source_time: None,
                device,
                ctx,
                winrt_device,
                _item: item,
                frame_pool,
                session,
                staging: None,
                width: size.Width as usize,
                height: size.Height as usize,
            })
        }
    }

    fn drain_latest_frame(&mut self) -> Result<Direct3D11CaptureFrame, CaptureStatus> {
        let mut latest: Option<Direct3D11CaptureFrame> = None;
        // The pool holds two frames. A successful null frame is exposed by
        // windows-rs as Error::empty(). Preserve actual device errors.
        for _ in 0..2 {
            match self.frame_pool.TryGetNextFrame() {
                Ok(frame) => {
                    if let Some(old) = latest.replace(frame) {
                        let _ = old.Close();
                    }
                }
                Err(e) if e.code().is_ok() => break,
                Err(_) => {
                    if let Some(old) = latest {
                        let _ = old.Close();
                    }
                    return Err(CaptureStatus::Error);
                }
            }
        }
        let frame = latest.ok_or(CaptureStatus::Unchanged)?;
        let Ok(size) = frame.ContentSize() else {
            let _ = frame.Close();
            return Err(CaptureStatus::Error);
        };
        if size.Width <= 0 || size.Height <= 0 {
            let _ = frame.Close();
            return Err(CaptureStatus::Unchanged);
        }
        if (self.width, self.height) != (size.Width as usize, size.Height as usize) {
            // The first resized frame still uses the old pool's texture dimensions.
            let _ = frame.Close();
            self.frame_pool
                .Recreate(
                    &self.winrt_device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    size,
                )
                .map_err(|_| CaptureStatus::Error)?;
            (self.width, self.height) = (size.Width as usize, size.Height as usize);
            self.staging = None;
            return Err(CaptureStatus::Unchanged);
        }
        Ok(frame)
    }

    pub(super) fn grab(
        &mut self,
        size: (usize, usize),
        origin: impl FnOnce((usize, usize)) -> Option<(usize, usize)>,
        out_bgra: &mut Vec<u8>,
        probe: impl FnOnce(&ID3D11Device, &ID3D11DeviceContext, &ID3D11Texture2D, (usize, usize)),
    ) -> CaptureStatus {
        let frame = match self.drain_latest_frame() {
            Ok(frame) => frame,
            Err(status) => return status,
        };
        if self.trace_frames {
            self.source_time = frame.SystemRelativeTime().ok().map(|t| t.Duration);
        }
        unsafe {
            let Ok(surface) = frame.Surface() else {
                let _ = frame.Close();
                return CaptureStatus::Error;
            };
            let Ok(access) = surface.cast::<IDirect3DDxgiInterfaceAccess>() else {
                let _ = frame.Close();
                return CaptureStatus::Error;
            };
            let Ok(tex) = access.GetInterface::<ID3D11Texture2D>() else {
                let _ = frame.Close();
                return CaptureStatus::Error;
            };

            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            let fw = desc.Width as usize;
            let fh = desc.Height as usize;
            if (fw, fh) != (self.width, self.height) {
                let _ = frame.Close();
                return CaptureStatus::Unchanged;
            }

            let Some((left, top)) = origin((fw, fh)) else {
                let _ = frame.Close();
                return CaptureStatus::Unchanged;
            };
            if size.0 == 0
                || size.1 == 0
                || size.0 > fw
                || size.1 > fh
                || left > fw - size.0
                || top > fh - size.1
            {
                let _ = frame.Close();
                return CaptureStatus::Error;
            }
            if self.staging.as_ref().map(|s| s.0) != Some(size) {
                let mut sdesc = desc;
                sdesc.Width = size.0 as u32;
                sdesc.Height = size.1 as u32;
                sdesc.Usage = D3D11_USAGE_STAGING;
                sdesc.BindFlags = 0;
                sdesc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                sdesc.MiscFlags = 0;
                sdesc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
                let mut stg = None;
                if self
                    .device
                    .CreateTexture2D(&sdesc, None, Some(&mut stg))
                    .is_err()
                {
                    let _ = frame.Close();
                    return CaptureStatus::Error;
                }
                self.staging = stg.map(|tex| (size, tex));
            }

            let Some((_, staging)) = &self.staging else {
                let _ = frame.Close();
                return CaptureStatus::Error;
            };

            probe(&self.device, &self.ctx, &tex, (left, top));
            let pending = self.detector.as_mut().and_then(|detector| {
                detector
                    .dispatch(&self.device, &self.ctx, &tex, (left, top), size)
                    .unwrap_or(false)
                    .then_some(detector)
            });
            let _readback = crate::telemetry::span("capture_wgc_readback");
            if size == (fw, fh) {
                self.ctx.CopyResource(staging, &tex);
            } else {
                // The window frame is not part of the client's BGRA image.
                let region = D3D11_BOX {
                    left: left as u32,
                    top: top as u32,
                    front: 0,
                    right: (left + size.0) as u32,
                    bottom: (top + size.1) as u32,
                    back: 1,
                };
                self.ctx
                    .CopySubresourceRegion(staging, 0, 0, 0, 0, &tex, 0, Some(&region));
            }
            let status = readback::receive(&self.ctx, staging, size, out_bgra);
            self.whispers = pending.and_then(|detector| detector.bounds(&self.ctx,size).ok().flatten());
            let _ = frame.Close();
            status
        }
    }
}

impl Drop for FramePool {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.frame_pool.Close();
    }
}
