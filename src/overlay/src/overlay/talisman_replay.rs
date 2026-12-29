//! Optional native offscreen check. No game or input required.
use super::*;
use crate::desktop_session::Selection;
use crate::paragon::Frame;
use crate::talisman::Plan;
use windows::Win32::Graphics::Gdi::GetPixel;

impl Direct2DOverlay {
    /// Inspect the actual overlay DIB for one authorized original. No card
    /// or pointer is supplied. Never composite the overlay into the source.
    pub(crate) fn inspect_wheel_paint(
        selection: &Selection,
        plans: &crate::runtime::Plans,
        frame: &Frame<'_>,
        view: crate::talisman::View,
    ) -> serde_json::Value {
        use crate::{talisman::{LABELS, SLOTS}, ui_layout::Anchor};
        let build = &selection.build;
        let (width, height) = (frame.width, frame.height);
        let mut layer = Self::layer(width as i32, height as i32,
            build.variants.iter().map(|v| v.name.clone()).collect()).unwrap();
        layer.variant_idx = selection.variant;
        let target = WindowTarget { hwnd: layer.hwnd, left: 0, top: 0, width, height };
        let display = crate::runtime::Display {
            feedback: Feedback { talisman: Some(view), ..Default::default() },
            plans: Some(plans),
            ..Default::default()
        };
        let mut finished = false;
        assert!(!layer.render_if(build, target, Some(frame.pixels), &display, None, || {
            finished = true;
            false
        }));
        assert!(finished && !layer.board_target_active);
        let pixel = |u: i32, v: i32| {
            // SAFETY: the memory DC and its rendered bitmap live until layer drops.
            let color = unsafe { GetPixel(layer.mem_dc, u, v) }.0;
            assert_ne!(color, u32::MAX, "wheel sample outside client");
            color
        };
        let map = |x, y| Anchor::Right.xy(width as i32, height as i32, x, y);
        let center_ink = |(x, y): (i32, i32)| {
            let (l, t) = map(x - 8, y - 8);
            let (r, b) = map(x + 8, y + 8);
            (l..=r).any(|u| (t..=b).any(|v| pixel(u, v) != 0))
        };
        // Search each icon's entire lower-right quadrant for the mint-green
        // check stroke. Count both absent targets and slots with no match.
        let checks = LABELS.map(|(x, y)| {
            let (l, t) = map(x, y);
            let (r, b) = map(x + 40, y + 40);
            (l..=r).flat_map(|u| (t..=b).map(move |v| (u, v)))
                .filter(|&(u, v)| {
                    let [r, g, b, _] = pixel(u, v).to_le_bytes();
                    (87..=117).contains(&r) && (211..=238).contains(&g) && (148..=180).contains(&b)
                }).count()
        });
        serde_json::json!({
            "green":checks, "icons":LABELS.map(center_ink), "slots":SLOTS.map(center_ink),
        })
    }
}

#[test]
#[ignore = "Windows Direct2D, packaged ORT and D4_IMPORT_EXPORT"]
fn offscreen_talisman_icons_stay_outside_the_original_slots() {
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
    let plan = Plan::new(&build, variant).unwrap();
    let target = WindowTarget {
        hwnd: layer.hwnd,
        left: -30000,
        top: -30000,
        width: 2560,
        height: 1440,
    };
    for suffix in ["", "-compare", "-wide", "-seals"] {
        let mut img = image::open(format!(
            "../../test/fixtures/talisman/season-talisman{suffix}.png"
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
        let talisman = plan.read(&f);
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
            assert_eq!(color(x - 23, y - 31), 0);
        }
        for (x, y) in crate::talisman::LABELS {
            assert!((-10..=10).any(|dx| color(x + dx, y) != 0));
        }
        assert_eq!(color(2088, 514), 0);
        assert_eq!(color(1909, 415), 0);
    }
    // The same paint pass must keep wheel labels and draw an ordinary
    // tooltip separately. Verify actual pixels on the Direct2D surface.
    let mut img = image::open("../../test/fixtures/equipment/helm-combo.png")
        .unwrap()
        .into_rgba8();
    for p in img.pixels_mut() {
        p.0.swap(0, 2);
    }
    let mut scan = crate::affix::AffixScanner::new(std::path::Path::new("../../data"), false);
    let mut wheel = image::open("../../test/fixtures/talisman/season-talisman.png")
        .unwrap()
        .into_rgba8();
    for p in wheel.pixels_mut() {
        p.0.swap(0, 2);
    }
    let talisman = plan
        .read(&Frame {
            pixels: wheel.as_raw(),
            width: 2560,
            height: 1440,
        })
        .unwrap();
    let started = std::time::Instant::now();
    scan.set_build(&build, vec![]);
    while scan.views()[0].is_none() {
        scan.update_global(
            img.as_raw(),
            (2560, 1440),
            &build.variants[variant].gear_affixes,
            true,
            None,
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(12),
            "{:?}",
            scan.issue()
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let plans = crate::runtime::Plans::new(&build, variant);
    let mut publication = crate::runtime::Publication {
        show: true,
        guidance: true,
        content: crate::runtime::Display {
            plans: Some(&plans),
            feedback: Feedback {
                talisman: Some(talisman),
                ..Default::default()
            },
            ..Default::default()
        },
    };
    publication.global_card(&scan, crate::runtime::schedule::CardPolicy::AllowGlobal);
    assert!(publication.content.feedback.talisman.is_some());
    let mark = publication.content.affixes[0].unwrap().rows[0];
    assert!(layer.render_if(
        &build,
        target,
        Some(img.as_raw()),
        &publication.content,
        None,
        || true
    ));
    let painted = |x, y| unsafe { GetPixel(layer.mem_dc, x, y).0 != 0 };
    assert!(painted(mark.x, mark.y + mark.h / 2));
    for (x, y) in crate::talisman::LABELS {
        assert!((-10..=10).any(|dx| painted(x + dx, y)));
    }
    layer.set_window_active(false);
}

#[test]
fn a_bag_hover_never_submits_a_charm_or_its_comparison() {
    use crate::{affix::AffixScanner, talisman::Goal};
    let plan = std::sync::Arc::new(Plan {
        slots: std::array::from_fn(|_| {
            Some(Goal {
                name: "神符".into(),
                icon: 1332695357,
                quality: Some("Unique".into()),
                verified: true,
            })
        }),
    });
    let mut scanner = AffixScanner::new(std::path::Path::new("../../data"), true);
    for suffix in ["-bag", "-compare", "-seals", "-blue", "-yellow"] {
        let mut im = image::open(format!(
            "../../test/fixtures/talisman/season-talisman{suffix}.png"
        ))
        .unwrap()
        .into_rgba8();
        for p in im.pixels_mut() {
            p.0.swap(0, 2);
        }
        for _ in 0..3 {
            scanner.update_talisman(&im, (2560, 1440), &plan, (2314, 1010), true, None);
        }
        assert_eq!(scanner.scans_started(), 0);
        assert!(scanner.views().iter().all(Option::is_none));
    }
}
