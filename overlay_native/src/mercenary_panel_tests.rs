use super::*;
use crate::character_class::ClassFrame;
use crate::feedback::Feedback;
use crate::scene::{self, Scene, SceneTracker};
use serde_json::{json, Value};
use std::hint::black_box;
use std::path::Path;

fn frame(img: &image::RgbaImage) -> Frame<'_> {
    Frame {
        pixels: img.as_raw(),
        width: img.width() as usize,
        height: img.height() as usize,
    }
}
fn image(path: impl AsRef<Path>) -> image::RgbaImage {
    let mut img = image::open(path).unwrap().into_rgba8();
    for pixel in img.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    img
}
fn screenshot() -> image::RgbaImage {
    image("tests/fixtures/mercenary/eternal-mercenary.png")
}

fn build(id: &str) -> BuildData {
    let raw: Value = serde_json::from_str(include_str!("../tests/mercenary-11.json")).unwrap();
    let plan = raw["plans"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["bd"] == id)
        .unwrap();
    let variants: Vec<_> = plan["choices"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, p)| json!({"source":{"number":i+1,"mercenary":p},"name":"test","nodes":[],"totalPoints":0}))
        .collect();
    serde_json::from_value(json!({"bd":id,"title":"test","source":{"version":1,"revision":plan["revision"],"catalogs":{"mercenary":raw["url"]},"issues":[]},
        "variants":variants,"mercenaryCatalog":raw["catalog"]})).unwrap()
}

#[test]
fn real_home_keeps_both_roles_separate_when_switching_plans() {
    let img = screenshot();
    let f = frame(&img);
    let class = ClassFrame::new(f.pixels, f.width, f.height).unwrap();
    assert_eq!(scene::classify(&f, class), Scene::Mercenary);
    let b = build("25BM");
    let plan = Plan::new(&b, 4).unwrap();
    assert_eq!(plan.primary, RAHEIR.0);
    assert_eq!(plan.selected, [2, 5, 9, 15]);
    let view = plan.read(&f).unwrap();
    assert_eq!(
        view.summary(),
        "主佣兵 拉赫尔已激活 · 符合攻略  |  援兵 奥德金已激活 · 攻略选瓦尔亚纳"
    );
    assert_eq!(
        view.marks(),
        [
            Some(Mark::Line {
                x: 2006,
                y: 414,
                w: 67,
                matched: true
            }),
            Some(Mark::Line {
                x: 1919,
                y: 868,
                w: 44,
                matched: false
            }),
            None,
            None,
            None,
            None
        ]
    );
    let both = Plan::new(&b, 3).unwrap().read(&f).unwrap();
    assert_eq!(both.summary().matches("符合攻略").count(), 2);
    let other = Plan::new(&build("25Cq"), 3).unwrap().read(&f).unwrap();
    assert_eq!(
        other.summary(),
        "主佣兵 拉赫尔已激活 · 攻略选苏波  |  援兵 奥德金已激活 · 攻略选拉赫尔"
    );
    assert_eq!(
        other.marks()[0],
        Some(Mark::Line {
            x: 1925,
            y: 376,
            w: 158,
            matched: false
        })
    );
    assert_eq!(other.marks()[1], view.marks()[1]);
    assert_eq!(
        Plan::new(&build("25At"), 5).unwrap().read(&f).unwrap().marks()[1],
        None
    );
    assert!(Plan::new(&build("25xz"), 5).is_none());
    assert!(Plan::new(&b, 9).is_none());
    let feedback = Feedback {
        mercenary: Some(view),
        ..Default::default()
    };
    assert_eq!(feedback.summary(), view.summary());
    let mut tracker = SceneTracker::default();
    tracker.observe(Scene::Mercenary);
    assert!(!feedback.visible_in(tracker.actionable(), true, false));
    tracker.observe(Scene::Mercenary);
    assert!(feedback.visible_in(tracker.actionable(), true, false));
    assert!(!feedback.visible_in(tracker.actionable(), false, false));
    assert!(!feedback.visible_in(tracker.actionable(), true, true));
    tracker.observe(Scene::Equipment);
    assert!(!feedback.visible_in(tracker.actionable(), true, false));
    tracker.observe(Scene::Equipment);
    assert!(!feedback.visible_in(tracker.actionable(), true, false));
    assert!(!Feedback::default().visible_in(Scene::Mercenary, true, false));
}

fn erase(img: &mut image::RgbaImage, x: u32, y: u32, w: u32, h: u32) {
    for v in y..y + h {
        for u in x..x + w {
            img.put_pixel(u, v, image::Rgba([0; 4]));
        }
    }
}

#[test]
fn active_requires_the_tab_title_role_name_face_and_own_row() {
    let img = screenshot();
    let plan = Plan::new(&build("25BM"), 4).unwrap();
    for (x, y, w, h) in [(2415, 11, 59, 54), (1680, 22, 91, 34), (2028, 117, 127, 39)] {
        let mut covered = img.clone();
        erase(&mut covered, x, y, w, h);
        assert!(plan.read(&frame(&covered)).is_none());
    }
    let mut old = frame(&img);
    old.width = 2559;
    assert!(!tab(&old));
    old.width = 2560;
    old.pixels = &old.pixels[..4096];
    assert!(!tab(&old));
    for row in 0..=1 {
        for (x, y, w, h) in [
            (1910, 345, 179, 33),
            (1910, 382, 68, 31),
            (1997, 382, 83, 31),
            (1770, 345, 95, 69),
            (1910, 437, 152, 16),
        ] {
            let mut covered = img.clone();
            erase(&mut covered, x, y + 492 * row, w, h);
            let view = plan.read(&frame(&covered)).unwrap();
            let marks = view.marks();
            assert_eq!(marks[row as usize], None, "row {row}, {x},{y}");
            assert!(marks[1 - row as usize].is_some());
            assert!(!view
                .summary()
                .contains(if row == 0 { "拉赫尔" } else { "奥德金" }));
        }
    }
    let mut hidden = img.clone();
    erase(&mut hidden, 1910, 382, 68, 31);
    erase(&mut hidden, 1910, 874, 68, 31);
    assert!(plan.read(&frame(&hidden)).is_none());
    // The correct name alone does not prove who occupies either role.
    let mut swapped = img.clone();
    for y in 0..77 {
        for x in 0..80 {
            swapped.put_pixel(1776 + x, 348 + y, *img.get_pixel(1772 + x, 840 + y));
            swapped.put_pixel(1772 + x, 840 + y, *img.get_pixel(1776 + x, 348 + y));
        }
    }
    assert!(plan.read(&frame(&swapped)).is_none());
}

#[test]
#[ignore = "negative 1440p tabs, panels and real 55 desktop selections"]
fn live_snapshots_and_separate_tabs() {
    let dir = |k| std::path::PathBuf::from(std::env::var_os(k).unwrap());
    let img = screenshot();
    let f = frame(&img);
    let mut count = [0; 5];
    for entry in std::fs::read_dir(dir("D4_IMPORT_EXPORT")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let sel: crate::desktop_session::Selection =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        count[0] += 1;
        let Some(plan) = Plan::new(&sel.build, sel.variant) else {
            continue;
        };
        let marks = plan.read(&f).unwrap().marks();
        for i in 0..2 {
            if let Some(Mark::Line { matched, .. }) = marks[i] {
                count[1 + 2 * i] += 1;
                count[2 + 2 * i] += usize::from(matched);
            }
        }
    }
    println!("snapshots, primary, matching primary, support, matching support {count:?}");
    assert_eq!(count, [55, 52, 19, 46, 14]);
    let all: Vec<_> = [
        (
            "D4_MERCENARY_FRAMES",
            [
                "eternal-raheir",
                "eternal-raheir-choice",
                "eternal-raheir-inspire",
                "eternal-aldkin",
                "eternal-sockets",
                "eternal-expertise",
            ],
        ),
        (
            "D4_SKILL_FRAMES",
            [
                "tree-side",
                "tree-full",
                "assign",
                "assign-kick",
                "pad-paragon-34",
                "expertise-axe",
            ],
        ),
    ]
    .into_iter()
    .flat_map(|(k, names)| names.into_iter().map(move |name| (k, name)))
    .collect();
    for (key, name) in all {
        let other = image(dir(key).join(format!("{name}.png")));
        let frame = frame(&other);
        assert!(!(tab(&frame) && home(&frame)), "{name}");
        if name.starts_with("eternal-raheir") || name == "eternal-aldkin" {
            assert!(tab(&frame), "{name}");
        }
    }
    let plan = Plan::new(&build("25BM"), 4).unwrap();
    let other = image("tests/fixtures/equipment/inventory-restored.png");
    let other = frame(&other);
    for (label, frame) in [("home", f), ("inventory", other)] {
        let t = std::time::Instant::now();
        for _ in 0..5000 {
            black_box(plan.read(black_box(&frame)));
        }
        println!("{label} read avg {:.4} us", t.elapsed().as_secs_f64() * 200.);
    }
}
