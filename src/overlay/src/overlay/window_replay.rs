use super::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, PM_NOREMOVE, WM_APP};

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
