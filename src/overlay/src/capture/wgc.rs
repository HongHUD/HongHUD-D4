//! WGC frame pool, GPU crop and readback. Callers create their own capture
//! item. The product only supplies the foreground Diablo IV window.
use super::{readback, CaptureStatus};
use crate::telemetry;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows::core::{Error, Interface};
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11ShaderResourceView, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};

/// Direct views include WGC decorations. A device-local copy is already
/// cropped to the client. Never keep a view across source-frame boundaries.
pub(super) struct ClientView {
    pub(super) input: ID3D11ShaderResourceView,
    pub(super) origin: (usize, usize),
    pub(super) size: (usize, usize),
}

pub(super) enum Readback {
    Client(Option<ClientView>),
    Reduced,
}

pub(super) struct FramePool {
    detector: Option<super::whispers::Detector>,
    pub(super) whispers: Option<super::whispers::Bounds>,
    pub(super) group: readback::Group,
    pub(super) source_time: Option<i64>,
    latest_timed_sample: Option<i64>,
    pub(super) device: ID3D11Device,
    pub(super) ctx: ID3D11DeviceContext,
    winrt_device: IDirect3DDevice,
    item: GraphicsCaptureItem,
    closed: Arc<AtomicBool>,
    closed_token: EventRegistrationToken,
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
            let closed = Arc::new(AtomicBool::new(false));
            let signal = closed.clone();
            let closed_token = item.Closed(&TypedEventHandler::new(move |_, _| {
                signal.store(true, Ordering::Release);
                Ok(())
            }))?;
            if let Err(error) = session.StartCapture() {
                let _ = item.RemoveClosed(closed_token);
                return Err(error);
            }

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
                source_time: None,
                latest_timed_sample: None,
                device,
                ctx,
                winrt_device,
                item,
                closed,
                closed_token,
                frame_pool,
                session,
                staging: None,
                group: readback::Group::First,
                width: size.Width as usize,
                height: size.Height as usize,
            })
        }
    }

    fn drain_latest_frame(&mut self) -> Result<Direct3D11CaptureFrame, CaptureStatus> {
        if self.closed.load(Ordering::Acquire) {
            return Err(CaptureStatus::Error);
        }
        let mut latest: Option<Direct3D11CaptureFrame> = None;
        // The pool holds two frames. A successful null frame is exposed by
        // windows-rs as Error::empty(). Preserve actual device errors.
        for _ in 0..2 {
            match self.frame_pool.TryGetNextFrame() {
                Ok(frame) => {
                    if let Some(old) = latest.replace(frame) {
                        telemetry::count("capture_wgc_superseded");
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
        let Some(frame) = latest else {
            // A static window need not deliver another frame. Only a definite
            // transport failure justifies reconnecting after an empty poll.
            return Err(if unsafe { self.device.GetDeviceRemovedReason() }.is_err() {
                CaptureStatus::Error
            } else {
                telemetry::count("capture_wgc_empty");
                CaptureStatus::Unchanged
            });
        };
        let Ok(size) = frame.ContentSize() else {
            let _ = frame.Close();
            return Err(CaptureStatus::Error);
        };
        if size.Width <= 0 || size.Height <= 0 {
            telemetry::count("capture_wgc_invalid_size");
            let _ = frame.Close();
            return Err(CaptureStatus::InvalidFrame);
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
            self.group = readback::Group::Rebuilt;
            telemetry::count("capture_wgc_resized");
            return Err(CaptureStatus::InvalidFrame);
        }
        Ok(frame)
    }

    pub(super) fn grab(
        &mut self,
        size: (usize, usize),
        origin: impl FnOnce((usize, usize)) -> Option<(usize, usize)>,
        out_bgra: &mut Vec<u8>,
        probe: impl FnOnce(&ID3D11Device, &ID3D11DeviceContext, &ID3D11Texture2D, (usize, usize)) -> Readback,
    ) -> CaptureStatus {
        let frame = match self.drain_latest_frame() {
            Ok(frame) => frame,
            Err(status) => return status,
        };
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
            let texture = (desc.Width as usize, desc.Height as usize);
            let Some((left, top)) = client_region((self.width, self.height), texture, size, origin) else {
                telemetry::count("capture_wgc_incomplete_client");
                let _ = frame.Close();
                return CaptureStatus::InvalidFrame;
            };
            // Compare source samples only inside this pool. QPC presentation
            // times can be ahead of the host clock. Never test their age.
            let source = frame.SystemRelativeTime().ok().map(|t| t.Duration).filter(|t| *t > 0);
            if let Some(status) = reject_or_advance(&mut self.latest_timed_sample, source) {
                telemetry::count(match status {
                    CaptureStatus::Unchanged => "capture_wgc_duplicate",
                    _ => "capture_wgc_out_of_order",
                });
                let _ = frame.Close();
                return status;
            }
            // Never attribute a previous timestamp to an untimed diagnostic.
            self.source_time = source;
            // A proven session exit needs neither a world-map pass nor a
            // client image. Never pass a partial or old buffer to a reader.
            let Readback::Client(view) = probe(&self.device, &self.ctx, &tex, (left, top)) else {
                out_bgra.clear();
                self.whispers = None;
                let _ = frame.Close();
                return CaptureStatus::NewFrame;
            };
            if self.staging.as_ref().map(|s| s.0) == Some(size) {
                self.group = readback::Group::Steady;
            } else {
                if self.staging.is_some() {
                    self.group = readback::Group::Rebuilt;
                }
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

            let pending = self.detector.as_mut().and_then(|detector| {
                let _dispatch = telemetry::span("capture_whispers_submit");
                let submitted = match view {
                    Some(view) => detector.dispatch_shared(&self.ctx, view),
                    None => detector.dispatch(&self.device, &self.ctx, &tex, (left, top), size)
                        .unwrap_or(false),
                };
                submitted.then_some(detector)
            });
            telemetry::bytes("capture_wgc_requested", size.0 * size.1 * 4);
            let _readback = telemetry::span("capture_wgc_readback");
            readback::copy_client(&self.ctx, &tex, staging, texture, (left, top), size);
            let status = readback::receive_timed(
                &self.ctx, staging, size, out_bgra, Some(self.group), None,
            );
            self.whispers = pending.and_then(|detector| {
                let _result = telemetry::span("capture_whispers_read");
                detector.bounds(&self.ctx, size).ok().flatten()
            });
            let _ = frame.Close();
            status
        }
    }
}

impl Drop for FramePool {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        let _ = self.frame_pool.Close();
    }
}

fn client_region(
    pool: (usize, usize),
    texture: (usize, usize),
    client: (usize, usize),
    origin: impl FnOnce((usize, usize)) -> Option<(usize, usize)>,
) -> Option<(usize, usize)> {
    if pool != texture || client.0 == 0 || client.1 == 0 {
        return None;
    }
    let (x, y) = origin(texture)?;
    (x <= texture.0.checked_sub(client.0)? && y <= texture.1.checked_sub(client.1)?)
        .then_some((x, y))
}

#[test]
fn only_a_complete_client_on_the_current_texture_is_usable() {
    let outer = (2562, 1390);
    let client = (2560, 1351);
    let window = |_| Some((1, 38));
    assert_eq!(client_region(outer, outer, client, window), Some((1, 38)));
    assert_eq!(client_region(client, client, client, |_| Some((0, 0))), Some((0, 0)));
    assert!(client_region(outer, client, client, |_| panic!("stale texture")).is_none());
    assert!(client_region(outer, outer, client, |_| None).is_none());
    assert!(client_region(outer, outer, client, |_| Some((1, 40))).is_none());
    assert!(client_region(outer, outer, client, |_| Some((3, 38))).is_none());
    assert!(client_region(client, client, outer, window).is_none());
    assert!(client_region(outer, outer, (2560, 0), window).is_none());
}

fn reject_or_advance(latest: &mut Option<i64>, current: Option<i64>) -> Option<CaptureStatus> {
    let current = current?;
    match *latest {
        Some(t) if current == t => Some(CaptureStatus::Unchanged),
        Some(t) if current < t => Some(CaptureStatus::InvalidFrame),
        _ => {
            *latest = Some(current);
            None
        }
    }
}

#[cfg(test)]
#[test]
fn source_timestamp_filters_repeated_and_older_deliveries_only() {
    use CaptureStatus::*;
    let mut latest = None;
    assert!(reject_or_advance(&mut latest, Some(8)).is_none());
    assert!(reject_or_advance(&mut latest, None).is_none());
    assert!(matches!(reject_or_advance(&mut latest, Some(8)), Some(Unchanged)));
    assert!(matches!(reject_or_advance(&mut latest, Some(7)), Some(InvalidFrame)));
    assert!(reject_or_advance(&mut latest, Some(9)).is_none());
    assert_eq!(latest, Some(9));
}
