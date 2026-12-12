//! Optional native offscreen check. No game or input required.
use super::*;
use crate::desktop_session::Selection;
use crate::paragon::Frame;
use crate::talisman::Plan;
use windows::Win32::Graphics::Gdi::GetPixel;

#[test]
#[ignore = "Windows Direct2D with D4_IMPORT_EXPORT"]
fn offscreen_talisman_locks_withdraw_on_bag() {
    let dir = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let Selection { build, variant, .. } =
        serde_json::from_slice(&std::fs::read(dir.join("25BM-5.json")).unwrap()).unwrap();
    let mut layer = Direct2DOverlay::layer(
        2560,
        1440,
        build.variants.iter().map(|v| v.name.clone()).collect(),
    )
    .unwrap();
    layer.variant_idx = variant;
    layer.talisman_plan = Plan::new(&build, variant);
    let target = WindowTarget {
        hwnd: layer.hwnd,
        left: -30000,
        top: -30000,
        width: 2560,
        height: 1440,
    };
    for suffix in ["", "-compare", "-wide", "-seals"] {
        let mut img = image::open(format!(
            "tests/fixtures/talisman/season-talisman{suffix}.png"
        ))
        .unwrap()
        .into_rgba8();
        for p in img.pixels_mut() {
            p.0.swap(0, 2);
        }
        let f = Frame {
            pixels: img.as_raw(),
            width: 2560,
            height: 1440,
        };
        let talisman = layer.talisman_plan.as_ref().unwrap().read(&f);
        assert!(talisman.is_some());
        assert!(layer.render(
            &build,
            &MatchResult::idle(0.),
            target,
            Some(f.pixels),
            None,
            None,
            None,
            [None, None],
            Feedback {
                talisman,
                ..Default::default()
            },
            None
        ));
        let color = |x, y| unsafe { GetPixel(layer.mem_dc, x, y) }.0;
        for (x, y) in [(2266, 415), (2088, 712)] {
            assert_eq!(color(x, y), 0);
            let expected = suffix != "-compare" && (suffix != "-seals" || x == 2266);
            assert_eq!(color(x - 23, y - 31) & 255 > 180, expected);
            assert_eq!(color(x + 23, y + 30) & 255 > 180, expected);
        }
        assert_eq!(color(2088, 514), 0);
        assert_eq!(color(1909, 415), 0);
    }
    layer.set_window_active(false);
}
