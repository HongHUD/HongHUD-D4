//! Optional 1440p offscreen compositing check, no game process required.
use super::*;
use crate::desktop_session::Selection;
use crate::mercenary_panel::Plan;
use crate::paragon::Frame;
use windows::Win32::Graphics::Gdi::GetPixel;
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, HTTRANSPARENT, WM_NCHITTEST};

#[test]
#[ignore = "Windows Direct2D with D4_IMPORT_EXPORT"]
fn offscreen_home() {
    let dir = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let Selection { build, variant, .. } =
        serde_json::from_slice(&std::fs::read(dir.join("25BM-5.json")).unwrap()).unwrap();
    let mut layer = Direct2DOverlay::layer(
        2560,
        1440,
        build.variants.iter().map(|v| v.name.clone()).collect(),
    )
    .unwrap();
    let target = WindowTarget {
        hwnd: layer.hwnd,
        left: -30000,
        top: -30000,
        width: 2560,
        height: 1440,
    };
    let mut img = image::open("tests/fixtures/mercenary/eternal-mercenary.png")
        .unwrap()
        .into_rgba8();
    for p in img.pixels_mut() {
        p.0.swap(0, 2);
    }
    let frame = Frame {
        pixels: img.as_raw(),
        width: 2560,
        height: 1440,
    };
    for index in [variant, 3] {
        layer.variant_idx = index;
        let mercenary = Plan::new(&build, index).unwrap().read(&frame);
        assert!(mercenary.is_some());
        let feedback = Feedback {
            mercenary,
            ..Default::default()
        };
        assert!(layer.render(
            &build,
            &MatchResult::idle(0.),
            target,
            Some(frame.pixels),
            None,
            None,
            None,
            [None, None],
            feedback,
            None
        ));
        assert_eq!(
            unsafe { SendMessageW(layer.hwnd, WM_NCHITTEST, WPARAM(0), LPARAM(0)).0 },
            HTTRANSPARENT as i32 as isize
        );
        let color = |x, y| unsafe { GetPixel(layer.mem_dc, x, y) }.0;
        let cyan = |x, y| color(x, y) & 255 < 20 && (color(x, y) >> 16) & 255 > 180;
        assert!(cyan(2030, 415));
        if index == variant {
            assert!(color(1945, 869) & 255 > 180);
            assert_eq!(color(2030, 907), 0);
        } else {
            assert!(cyan(2030, 907));
            assert_eq!(color(1945, 869), 0);
        }
        for (x, y) in [
            (1812, 382),
            (1940, 398),
            (2025, 397),
            (2102, 399),
            (2025, 889),
            (1807, 884),
            (2340, 37),
        ] {
            assert_eq!(color(x, y), 0);
        }
    }
    layer.set_window_active(false);
    assert!(!layer.window_shown);
}
