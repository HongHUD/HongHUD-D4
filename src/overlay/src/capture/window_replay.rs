//! Hardware check using only a window owned by this test process. The
//! window is non-activating, has ordinary Win32 chrome and a flat client.
//! No desktop or game capture, simulated user input or files are required.
use super::*;
use windows::{
    core::w,
    Win32::{
        Foundation::{COLORREF, HINSTANCE, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{
            BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect,
            UpdateWindow, PAINTSTRUCT,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            WinRT::{RoInitialize, RoUninitialize, RO_INIT_SINGLETHREADED},
        },
        UI::{
            HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            WindowsAndMessaging::*,
        },
    },
};
const CLASS: windows::core::PCWSTR = w!("HongHUDClientCaptureTest");

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        let mut paint = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut paint);
        let mut area = RECT::default();
        if GetClientRect(hwnd, &mut area).is_ok() {
            let brush = CreateSolidBrush(COLORREF(0xb65022));
            FillRect(dc, &area, brush);
            let _ = DeleteObject(brush);
            let accent = CreateSolidBrush(COLORREF(0x214ac9));
            area.bottom = 6;
            FillRect(dc, &area, accent);
            let _ = DeleteObject(accent);
        }
        let _ = EndPaint(hwnd, &paint);
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, w, l)
}
struct Window(HWND, HINSTANCE);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
            let _ = UnregisterClassW(CLASS, self.1);
        }
    }
}

#[test]
#[ignore = "Windows graphics session, WGC and D3D11 hardware. Captures only this test window"]
fn own_decorated_window_crops_title_and_recreates_after_resize() {
    std::thread::spawn(test_window).join().unwrap();
}

fn test_window() {
    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(procedure),
            lpszClassName: CLASS,
            style: CS_HREDRAW | CS_VREDRAW,
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS,
            w!("Capture test"),
            WS_OVERLAPPEDWINDOW,
            -8192,
            -8192,
            480,
            337,
            None,
            None,
            instance,
            None,
        )
        .unwrap();
        let window = Window(hwnd, instance);
        let mut capturer = ScreenCapturer::default();
        let mut pixels = ClientBuffer::default();
        for (index, (width, height)) in [(480, 337), (644, 415), (413, 306), (510, 299)]
            .into_iter()
            .enumerate()
        {
            // DWM can blank off-screen areas. Keep the whole client on a
            // monitor, without activating it or raising it over other windows.
            let x = (GetSystemMetrics(SM_CXSCREEN) - width - 64 - index as i32 * 5).max(0);
            let y = (GetSystemMetrics(SM_CYSCREEN) - height - 113).max(0);
            SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .unwrap();
            assert!(GameWindows::default().target(hwnd).is_none());
            let target = client_target(hwnd).unwrap();
            assert!(target.height < height as usize && target.width <= width as usize);
            if index == 3 {
                capturer.detach();
                assert_eq!((capturer.width, capturer.height), (0, 0));
                assert!(matches!(capturer.grab(&mut pixels), CaptureStatus::Error));
            }
            capturer.attach_window(target);
            assert!(capturer.wgc.is_some(), "WGC unavailable for test window");
            let t = Instant::now();
            let mut polls = 0;
            loop {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = InvalidateRect(hwnd, None, true);
                let _ = UpdateWindow(hwnd);
                std::thread::sleep(Duration::from_millis(16));
                polls += 1;
                match capturer.grab(&mut pixels) {
                    CaptureStatus::Error => {
                        panic!("WGC device or frame failure at {target:?}, poll {polls}")
                    }
                    CaptureStatus::NewFrame => {
                        let (w, h) = (target.width, target.height);
                        assert_eq!(
                            (capturer.width, capturer.height, pixels.len()),
                            (w, h, w * h * 4)
                        );
                        let pixel = |x: usize, y: usize| &pixels[4 * (y * w + x)..][..3];
                        let blue = |p: &[u8]| p[0] > 135 && p[1] < 115 && p[2] < 75;
                        if blue(pixel(w / 2, h / 2)) {
                            for row in [0, 5] {
                                let p = pixel(w / 2, row);
                                assert!(
                                    p[0] < 70 && p[1] < 115 && p[2] > 156,
                                    "missing top stripe at {row}: {p:?}"
                                );
                            }
                            for (x, y) in [(w / 2, 6), (0, h / 2), (w - 1, h / 2), (w / 2, h - 1)] {
                                assert!(
                                    blue(pixel(x, y)),
                                    "non-client pixels at {x},{y} {:?}",
                                    pixel(x, y)
                                );
                            }
                            println!("WGC outer={width}x{height} client={w}x{h} polls={polls} elapsed={:?}",t.elapsed());
                            break;
                        }
                    }
                    CaptureStatus::Unchanged | CaptureStatus::InvalidFrame => (),
                }
                assert!(
                    t.elapsed() < Duration::from_millis(2500),
                    "no client pixels at {target:?}"
                );
            }
        }
        capturer.detach();
        drop(window);
        let _ = SetThreadDpiAwarenessContext(previous);
        RoUninitialize();
    }
}
