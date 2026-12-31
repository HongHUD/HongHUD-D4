use super::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, PM_NOREMOVE, WM_APP};

// DXGI reports the process on this adapter, including driver allocations.
// Do not infer residency from surface dimensions or assert a driver budget.
fn report_usage(stage: &str) -> windows::core::Result<()> {
    use windows::Win32::Graphics::Dxgi::*;
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for index in 0.. {
            let device = match factory.EnumAdapters1(index) {
                Ok(adapter) => adapter,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(e),
            };
            let desc = device.GetDesc1()?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 { continue; }
            let Ok(adapter) = device.cast::<IDXGIAdapter3>() else { continue; };
            let query = |group| {
                let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                adapter.QueryVideoMemoryInfo(0, group, &mut info).ok().map(|_| info.CurrentUsage)
            };
            eprintln!("surface_memory {}", serde_json::json!({
                "stage": stage, "luid":[desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart],
                "local":query(DXGI_MEMORY_SEGMENT_GROUP_LOCAL),
                "nonlocal":query(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL),
            }));
        }
    }
    Ok(())
}

// Resource ownership only. No image, game window, rendering or presentation.
#[test]
#[ignore = "requires a Windows desktop, hardware D3D11 and DirectComposition"]
fn hidden_surface_moves_without_rebinding_and_retires_on_demand() {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};
    report_usage("initial").unwrap();
    let mut layer = Direct2DOverlay::layer(1920, 1080, vec![]).unwrap();
    report_usage("standby").unwrap();
    let target = WindowTarget { hwnd: layer.hwnd, left: 0, top: 0, width: 1920, height: 1080 };
    let dc = layer.d2d_rt.clone();
    layer.select_board_target(true, target);
    assert!(layer.board_target_active);
    report_usage("allocated").unwrap();
    let hwnd = layer.board_surface.as_ref().unwrap().hwnd;
    let texture = layer.d2d_rt.as_raw();
    assert_ne!(texture, dc.as_raw());
    for left in [-32, 64, 0] {
        let moved = WindowTarget { left, top: 12, ..target };
        layer.select_board_target(true, moved);
        let surface = layer.board_surface.as_ref().unwrap();
        assert!(surface.bounds == moved);
        assert_eq!(surface.hwnd, hwnd);
        assert_eq!(layer.d2d_rt.as_raw(), texture);
        let mut rect = RECT::default();
        unsafe {
            GetWindowRect(hwnd, &mut rect).unwrap();
            assert!(!IsWindowVisible(hwnd).as_bool());
        }
        assert_eq!((rect.left, rect.top), (left, 12));
    }
    report_usage("moved").unwrap();
    let rows = boss_badge::status_rows(1920, 1080);
    assert!(rows < target.height);
    let short = WindowTarget { height: rows, ..target };
    for dimensions in [short, target, short, target] {
        let started = std::time::Instant::now();
        layer.select_board_target(true, dimensions);
        let elapsed = started.elapsed();
        let surface = layer.board_surface.as_ref().unwrap();
        assert_eq!(surface.hwnd, hwnd, "resizing recreated the window");
        assert!(surface.bounds == dimensions && layer.board_target_active);
        let size = unsafe { layer.d2d_rt.GetPixelSize() };
        assert_eq!((size.width as usize, size.height as usize), (dimensions.width, dimensions.height));
        eprintln!("surface_resize rows={} us={}", dimensions.height, elapsed.as_micros());
        report_usage(if dimensions.height == rows { "compact" } else { "expanded" }).unwrap();
    }
    layer.release_surfaces();
    report_usage("retired").unwrap();
    assert_eq!(layer.d2d_rt.as_raw(), dc.as_raw());
    assert!(layer.other_target.is_none() && layer.board_surface.is_none());
    assert!(!layer.board_target_active && !layer.window_shown);
    layer.select_board_target(true, target);
    assert!(layer.board_target_active);
    layer.select_board_target(false, target);
    assert!(!layer.board_target_active && layer.board_surface.is_some());
    layer.resize_surface(1920, 1080).unwrap();
    layer.release_surfaces();
    layer.release_surfaces();
    assert!(layer.other_target.is_none() && layer.board_surface.is_none());
    assert_eq!(layer.dc_size, (1, 1));
    assert_eq!(layer.d2d_rt.as_raw(), dc.as_raw());
    report_usage("reopened_and_retired").unwrap();
}

#[test]
#[ignore = "Windows desktop, two real top-level overlay windows"]
fn rapid_switch_dispatches_both_overlay_windows() {
    let mut main = Direct2DOverlay::layer(800, 600, vec![]).unwrap();
    let second = Direct2DOverlay::layer(800, 600, vec![]).unwrap();
    unsafe {
        let mut msg = MSG::default();
        for _ in 0..128 {
            PostMessageW(second.hwnd, WM_APP + 90, WPARAM(0), LPARAM(0)).unwrap();
            PostMessageW(main.hwnd, WM_APP + 91, WPARAM(0), LPARAM(0)).unwrap();
            main.poll_events(true, false);
            assert!(
                !PeekMessageW(&mut msg, second.hwnd, WM_APP + 90, WM_APP + 90, PM_NOREMOVE)
                    .as_bool(),
                "GPU window still has a queued message"
            );
        }
    }
}

#[test]
#[ignore = "Windows desktop and DirectComposition"]
fn hud_recovers_after_composition_loss() {
    let build = BuildData::load(std::path::Path::new("../../test/fixtures/build_25BM.json")).unwrap();
    let mut hud = Direct2DOverlay::layer(800, 600, vec!["hud".into()]).unwrap();
    let game = Direct2DOverlay::layer(800, 600, vec![]).unwrap();
    let target = WindowTarget { hwnd: game.hwnd, left: -30000, top: -30000, width: 800, height: 600 };
    let draw = |hud: &mut Direct2DOverlay, target, allow| {
        hud.render_if(&build, target, None, &crate::runtime::Display::default(), None, || allow)
    };
    assert!(draw(&mut hud, target, true));
    assert!(hud.composited_board());
    assert_eq!(hud.dc_size, (1, 1));
    hud.composition_failed("test_device_loss");
    assert!(!hud.composition_retry_due());
    assert!(draw(&mut hud, target, true));
    assert!(!hud.composited_board());
    assert_eq!(hud.dc_size, (800, 600));
    assert!(hud.board_surface.is_none());
    hud.retry_at = Some(std::time::Instant::now());
    assert!(hud.composition_retry_due());
    assert!(!draw(&mut hud, target, false));
    assert_eq!(hud.failures, 1);
    assert!(draw(&mut hud, target, true));
    assert!(hud.composited_board());
    assert_eq!(hud.failures, 0);
    assert!(draw(&mut hud, WindowTarget { width: 900, ..target }, true));
    assert!(hud.composited_board());
    assert_eq!(hud.board_surface.as_ref().unwrap().bounds.width, 900);
}
