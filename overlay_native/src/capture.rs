use crate::telemetry::{self, Level};
use windows::core::{factory, Error, Interface};
use std::time::{Duration, Instant};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, SRCCOPY,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowRect, GetWindowTextW, IsWindow,
    SM_CXSCREEN, SM_CYSCREEN,
};

#[derive(Clone, Copy)]
pub enum CaptureStatus {
    NewFrame,
    Unchanged,
    Error,
}

#[derive(Clone, Copy, Debug)]
pub enum CaptureScene {
    Idle,
    Equipment,
    Tree,
}

#[derive(Default)]
pub struct CapturePace {
    next: Option<Instant>,
    active_until: Option<Instant>,
    still_samples: usize,
}

impl CapturePace {
    pub fn ready(&self, now: Instant) -> bool {
        self.next.is_none_or(|next| now >= next)
    }

    pub fn wake(&mut self) {
        *self = Self::default();
    }

    pub fn expedite_confirmation(&mut self, now: Instant) {
        let deadline = now + Duration::from_millis(16);
        self.next = Some(self.next.map_or(deadline, |next| next.min(deadline)));
    }

    pub fn activity(&mut self, now: Instant, scene: CaptureScene) {
        let ms = match scene {
            CaptureScene::Idle => return,
            CaptureScene::Equipment => 150,
            CaptureScene::Tree => 100,
        };
        // A new burst can interrupt a long wait. Repeated input during that
        // burst extends it without skipping the minimum readback interval.
        if !self.active(now) {
            self.next = None;
        }
        self.active_until = Some(now + Duration::from_millis(ms));
        self.still_samples = 0;
    }

    fn active(&self, now: Instant) -> bool {
        self.active_until.is_some_and(|until| now < until)
    }

    pub fn sampled(&mut self, now: Instant, status: CaptureStatus, scene: CaptureScene) {
        // WGC can keep delivering frames for an otherwise static UI, so
        // only scene or input activity keeps an active scene in its burst.
        let ms = match (status, scene, self.active(now)) {
            (CaptureStatus::Error, _, _) => 30,
            (_, CaptureScene::Idle, _) => 96,
            (_, CaptureScene::Equipment, true) => 30,
            (_, CaptureScene::Equipment, false) => 70,
            (_, CaptureScene::Tree, true) => 16,
            (_, CaptureScene::Tree, false) => {
                let delays = [24, 32, 48, 64];
                let delay = delays[self.still_samples];
                self.still_samples = (self.still_samples + 1).min(delays.len() - 1);
                delay
            }
        };
        self.next = Some(now + Duration::from_millis(ms));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowTarget {
    pub hwnd: HWND,
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
}

pub fn get_mouse_state() -> (i32, i32, bool) {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let lbtn = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
        (pt.x, pt.y, lbtn)
    }
}

/// If Diablo IV is currently the foreground window, return its HWND and screen rect.
pub fn get_foreground_diablo() -> Option<WindowTarget> {
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len <= 0 {
            return None;
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        if !title.contains("Diablo IV") && !title.contains("暗黑破坏神") {
            return None;
        }
        let mut r = RECT::default();
        let bounds = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut r as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        );
        if bounds.is_err() && GetWindowRect(hwnd, &mut r).is_err() {
            return None;
        }
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w < 640 || h < 480 {
            return None;
        }
        Some(WindowTarget {
            hwnd,
            left: r.left,
            top: r.top,
            width: w as usize,
            height: h as usize,
        })
    }
}

pub fn primary_screen_size() -> (usize, usize) {
    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN).max(640) as usize;
        let h = GetSystemMetrics(SM_CYSCREEN).max(480) as usize;
        (w, h)
    }
}

/// Single-Window Windows.Graphics.Capture (WGC) backend (`CreateForWindow(d4_hwnd)`):
/// - Captures ONLY the Diablo IV window (never the full desktop / taskbar / other apps)
/// - Does NOT compete with RustDesk's monitor capture session
/// - Automatically hides cursor & Win11 yellow border
/// - Lazily created when Diablo IV is active and automatically rebuilt on HWND/size change
struct WgcWindowBackend {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    winrt_device: IDirect3DDevice,
    _item: GraphicsCaptureItem,
    frame_pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    staging_full: Option<ID3D11Texture2D>,
    width: usize,
    height: usize,
}

impl WgcWindowBackend {
    fn try_new(hwnd: HWND) -> windows::core::Result<Self> {
        unsafe {
            if hwnd.0.is_null() || !IsWindow(hwnd).as_bool() {
                return Err(Error::new(E_INVALIDARG, "Invalid capture window"));
            }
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

            // Capture ONLY the Diablo IV HWND (NOT the whole monitor!)
            let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            let item: GraphicsCaptureItem = interop.CreateForWindow(hwnd)?;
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
                device,
                ctx,
                winrt_device,
                _item: item,
                frame_pool,
                session,
                staging_full: None,
                width: size.Width as usize,
                height: size.Height as usize,
            })
        }
    }

    fn drain_latest_frame(&mut self) -> Result<Direct3D11CaptureFrame, CaptureStatus> {
        let mut latest: Option<Direct3D11CaptureFrame> = None;
        while let Ok(frame) = self.frame_pool.TryGetNextFrame() {
            if let Some(old) = latest.replace(frame) {
                let _ = old.Close();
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
            self.staging_full = None;
            return Err(CaptureStatus::Unchanged);
        }
        Ok(frame)
    }

    fn grab(&mut self, out_bgra: &mut Vec<u8>) -> CaptureStatus {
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
            let fw = desc.Width as usize;
            let fh = desc.Height as usize;
            if (fw, fh) != (self.width, self.height) {
                let _ = frame.Close();
                return CaptureStatus::Unchanged;
            }

            if self.staging_full.is_none() {
                let mut sdesc = desc;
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
                self.staging_full = stg;
            }

            let Some(staging) = &self.staging_full else {
                let _ = frame.Close();
                return CaptureStatus::Error;
            };

            let _readback = crate::telemetry::span("capture_wgc_readback");
            self.ctx.CopyResource(staging, &tex);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            let ok = self
                .ctx
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .is_ok();
            if ok {
                let row_bytes = self.width * 4;
                let total = row_bytes * self.height;
                if out_bgra.len() != total {
                    out_bgra.resize(total, 0);
                }
                let pitch = mapped.RowPitch as usize;
                let src_ptr = mapped.pData as *const u8;
                for y in 0..self.height {
                    let src_slice = std::slice::from_raw_parts(src_ptr.add(y * pitch), row_bytes);
                    out_bgra[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(src_slice);
                }
                self.ctx.Unmap(staging, 0);
            }
            let _ = frame.Close();
            if ok {
                CaptureStatus::NewFrame
            } else {
                CaptureStatus::Error
            }
        }
    }
}

impl Drop for WgcWindowBackend {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.frame_pool.Close();
    }
}

struct GdiBackend {
    mem_dc: HDC,
    bitmap: HBITMAP,
    bits_ptr: *const u8,
    width: usize,
    height: usize,
}

impl GdiBackend {
    fn new(width: usize, height: usize) -> Option<Self> {
        unsafe {
            let screen_dc = GetDC(HWND::default());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = width as i32;
            bmi.bmiHeader.biHeight = -(height as i32);
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0;
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let bitmap =
                CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            SelectObject(mem_dc, bitmap);
            ReleaseDC(HWND::default(), screen_dc);
            Some(Self {
                mem_dc,
                bitmap,
                bits_ptr: bits as *const u8,
                width,
                height,
            })
        }
    }

    fn grab(&self, target: WindowTarget, out_bgra: &mut Vec<u8>) -> CaptureStatus {
        let _readback = crate::telemetry::span("capture_gdi_readback");
        unsafe {
            let screen_dc = GetDC(HWND::default());
            let ok = BitBlt(
                self.mem_dc,
                0,
                0,
                self.width as i32,
                self.height as i32,
                screen_dc,
                target.left,
                target.top,
                SRCCOPY,
            )
            .is_ok();
            ReleaseDC(HWND::default(), screen_dc);
            if !ok {
                return CaptureStatus::Error;
            }
            let total = self.width * self.height * 4;
            if out_bgra.len() != total {
                out_bgra.resize(total, 0);
            }
            let src = std::slice::from_raw_parts(self.bits_ptr, total);
            out_bgra.copy_from_slice(src);
            CaptureStatus::NewFrame
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_readbacks_stay_at_96_ms_and_wake_resumes_immediately() {
        let start = Instant::now();
        let mut pace = CapturePace::default();
        let mut reads = 0;
        for ms in 0..1000 {
            let now = start + Duration::from_millis(ms);
            if pace.ready(now) {
                reads += 1;
                pace.sampled(now, CaptureStatus::NewFrame, CaptureScene::Idle);
            }
        }
        assert_eq!(reads, 11);
        println!("idle schedule allowed {reads} readbacks in 1 simulated second");
        pace.wake();
        assert!(pace.ready(start));
    }

    #[test]
    fn pending_scene_gets_a_prompt_follow_up_without_changing_the_idle_schedule() {
        let start = Instant::now();
        let mut pace = CapturePace::default();
        pace.sampled(start, CaptureStatus::NewFrame, CaptureScene::Idle);
        pace.expedite_confirmation(start);
        assert!(!pace.ready(start + Duration::from_millis(15)));
        let follow_up = start + Duration::from_millis(16);
        assert!(pace.ready(follow_up));

        pace.sampled(follow_up, CaptureStatus::Unchanged, CaptureScene::Idle);
        assert!(!pace.ready(follow_up + Duration::from_millis(95)));
        assert!(pace.ready(follow_up + Duration::from_millis(96)));
    }

    #[test]
    fn equipment_burst_wakes_at_once_and_repeated_motion_keeps_its_cap() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let scene = CaptureScene::Equipment;
        let mut pace = CapturePace::default();
        pace.sampled(start, CaptureStatus::NewFrame, scene);
        assert!(!pace.ready(at(69)));
        assert!(pace.ready(at(70)));
        pace.activity(at(20), scene);
        assert!(pace.ready(at(20)));
        pace.sampled(at(20), CaptureStatus::NewFrame, scene);
        pace.activity(at(29), scene);
        assert!(!pace.ready(at(49)));
        assert!(pace.ready(at(50)));
        pace.sampled(at(179), CaptureStatus::NewFrame, scene);
        assert!(!pace.ready(at(248)));
        assert!(pace.ready(at(249)));
    }

    #[test]
    fn tree_drag_and_tracking_back_off_even_when_frames_keep_arriving() {
        let mut now = Instant::now();
        let scene = CaptureScene::Tree;
        let mut pace = CapturePace::default();
        pace.activity(now, scene);
        pace.sampled(now, CaptureStatus::Unchanged, scene);
        assert!(!pace.ready(now + Duration::from_millis(15)));
        assert!(pace.ready(now + Duration::from_millis(16)));
        now += Duration::from_millis(100);
        for delay in [24, 32, 48, 64, 64] {
            pace.sampled(now, CaptureStatus::NewFrame, scene);
            assert!(!pace.ready(now + Duration::from_millis(delay - 1)));
            now += Duration::from_millis(delay);
            assert!(pace.ready(now));
        }
        pace.sampled(now, CaptureStatus::NewFrame, scene);
        pace.activity(now + Duration::from_millis(1), scene);
        assert!(pace.ready(now + Duration::from_millis(1)));
    }

    #[test]
    fn failures_retry_after_30_ms_in_each_scene() {
        let now = Instant::now();
        for scene in [CaptureScene::Idle, CaptureScene::Equipment, CaptureScene::Tree] {
            let mut pace = CapturePace::default();
            pace.activity(now, scene);
            pace.sampled(now, CaptureStatus::Error, scene);
            assert!(!pace.ready(now + Duration::from_millis(29)), "{scene:?}");
            assert!(pace.ready(now + Duration::from_millis(30)), "{scene:?}");
        }
    }
}

impl Drop for GdiBackend {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.mem_dc);
            let _ = DeleteObject(self.bitmap);
        }
    }
}

pub struct ScreenCapturer {
    force_gdi: bool,
    wgc: Option<WgcWindowBackend>,
    gdi: Option<GdiBackend>,
    target: Option<WindowTarget>,
    pub width: usize,
    pub height: usize,
}

impl ScreenCapturer {
    pub fn new(force_gdi: bool) -> Self {
        Self {
            force_gdi,
            wgc: None,
            gdi: None,
            target: None,
            width: 0,
            height: 0,
        }
    }

    pub fn attach_window(&mut self, target: WindowTarget) {
        if self
            .target
            .is_none_or(|previous| previous.hwnd != target.hwnd)
        {
            self.wgc = if self.force_gdi {
                None
            } else {
                match WgcWindowBackend::try_new(target.hwnd) {
                    Ok(wgc) => {
                        telemetry::event(Level::Info, "capture_wgc_ready", "WGC capture initialized");
                        Some(wgc)
                    }
                    Err(error) => {
                        telemetry::event(Level::Warn, "capture_gdi_fallback", format_args!("WGC initialization failed, using GDI: {error}"));
                        None
                    }
                }
            };
        }
        self.target = Some(target);
        if self.wgc.is_none() {
            if self
                .gdi
                .as_ref()
                .is_none_or(|g| (g.width, g.height) != (target.width, target.height))
            {
                self.gdi = GdiBackend::new(target.width, target.height);
                if self.gdi.is_some() {
                    telemetry::event(Level::Info, "capture_gdi_ready", "GDI capture initialized");
                } else {
                    telemetry::event(Level::Error, "capture_gdi_init_failed", "GDI capture initialization failed");
                }
            }
            (self.width, self.height) = (target.width, target.height);
        }
    }

    pub fn detach(&mut self) {
        self.wgc = None;
        self.target = None;
    }

    pub fn backend(&self) -> &'static str {
        if self.wgc.is_some() { "WGC" } else { "GDI" }
    }

    pub fn grab(&mut self, out_bgra: &mut Vec<u8>) -> CaptureStatus {
        if let Some(w) = &mut self.wgc {
            let status = w.grab(out_bgra);
            (self.width, self.height) = (w.width, w.height);
            return status;
        }
        if let (Some(gdi), Some(target)) = (&self.gdi, self.target) {
            return gdi.grab(target, out_bgra);
        }
        CaptureStatus::Error
    }
}
