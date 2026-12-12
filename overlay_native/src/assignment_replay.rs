//! Native WGC replay; input images have the rest of the game masked.
//! The confirmed character is a separate input, never inferred from masks.
use super::*;
use crate::character_class::ClassFrame;
use crate::paragon::Frame;
use crate::scene::{classify, Scene, SceneTracker};
use crate::skill_progress::assignment::{self, Reader};

fn load() -> BuildData {
    let root = std::path::PathBuf::from(std::env::var_os("D4_SKILL_EXPORT").unwrap());
    let data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("25BM-5.json")).unwrap()).unwrap();
    serde_json::from_value::<BuildData>(data["build"].clone())
        .unwrap()
        .with_skill_plans()
}

fn pixels(name: &str) -> Vec<u8> {
    let root = if matches!(name, "seasonal-assign" | "eternal-assign") {
        std::path::PathBuf::from("tests/fixtures/class")
    } else {
        std::path::PathBuf::from(std::env::var_os("D4_SKILL_FRAMES").unwrap())
    };
    let mut image = image::open(root.join(format!("{name}.png")))
        .unwrap()
        .into_rgba8();
    assert_eq!(image.dimensions(), (2560, 1440));
    for px in image.pixels_mut() {
        px.0.swap(0, 2);
    }
    image.into_raw()
}

fn frame(pixels: &[u8]) -> Frame<'_> {
    Frame {
        width: 2560,
        height: 1440,
        pixels,
    }
}

fn scene(f: &Frame<'_>) -> Scene {
    classify(f, ClassFrame::new(f.pixels, f.width, f.height).unwrap())
}

#[test]
fn seasonal_assignment_requires_visible_categories() {
    let mut data = pixels("seasonal-assign");
    assert_eq!(scene(&frame(&data)), Scene::Assignment);
    for y in 642..676 {
        data[(y * 2560 + 1030) * 4..(y * 2560 + 1100) * 4].fill(0);
    }
    assert_ne!(scene(&frame(&data)), Scene::Assignment);
}

#[test]
#[ignore = "D4_SKILL_EXPORT with the 25BM six variants"]
fn seasonal_assignment_reuses_pixels_but_not_a_previous_plan() {
    let build = load();
    let data = pixels("seasonal-assign");
    let f = frame(&data);
    let mut reader = Reader::default();
    for (idx, count, marks, missing) in [
        (4, 4, vec![(1238, 2), (1154, 3)], vec![]),
        (
            0,
            2,
            vec![(1154, 3), (1238, 4), (1322, 5)],
            vec!["钢铁之肤"],
        ),
        (
            2,
            1,
            vec![(1154, 3), (1238, 4), (1322, 5)],
            vec!["钢铁之肤", "双重横扫"],
        ),
        (
            3,
            1,
            vec![(1070, 3), (1238, 4), (1322, 5)],
            vec!["狂乱", "钢铁之肤"],
        ),
        (4, 4, vec![(1238, 2), (1154, 3)], vec![]),
    ] {
        let variant = &build.variants[idx];
        let v = reader.read(&f, variant, Some("Barbarian")).unwrap();
        assert_eq!(v.marks(variant).collect::<Vec<_>>(), marks);
        let summary = v.summary(variant).unwrap();
        println!("25BM/{} {summary}", idx + 1);
        assert!(summary.starts_with(&format!("技能栏 {count}/6 同位")));
        assert_eq!(summary.matches("未装").count(), missing.len());
        for name in missing {
            assert!(summary.contains(&format!("{name} 未装")));
        }
        assert!(reader.read(&f, variant, Some("Druid")).is_none());
    }
}

#[test]
#[ignore = "D4_SKILL_EXPORT with the 25BM six variants"]
fn assignment_changes_realms_with_the_same_class_and_reader() {
    let build = load();
    let mut reader = Reader::default();
    let seasonal = pixels("seasonal-assign");
    let eternal = pixels("eternal-assign");
    for (pixels, index, text, marks) in [
        (
            &seasonal,
            4,
            "技能栏 4/6 同位 · 战吼 3→2 · 挑战怒吼 2→3",
            vec![(1238, 2), (1154, 3)],
        ),
        (&eternal, 4, "技能栏 5/6 同位 · 突刺打击 未装·目标5", vec![]),
        (
            &eternal,
            0,
            "技能栏 3/6 同位 · 钢铁之肤 5→2 · 战吼 2→4 · 狂战士之怒 4→5",
            vec![(1406, 2), (1154, 4), (1322, 5)],
        ),
        (&eternal, 4, "技能栏 5/6 同位 · 突刺打击 未装·目标5", vec![]),
        (
            &seasonal,
            4,
            "技能栏 4/6 同位 · 战吼 3→2 · 挑战怒吼 2→3",
            vec![(1238, 2), (1154, 3)],
        ),
    ] {
        let f = frame(pixels);
        assert_eq!(scene(&f), Scene::Assignment);
        let variant = &build.variants[index];
        let view = reader.read(&f, variant, Some("Barbarian")).unwrap();
        assert_eq!(view.summary(variant).as_deref(), Some(text));
        assert_eq!(view.marks(variant).collect::<Vec<_>>(), marks);
    }
}

#[test]
#[ignore = "D4_SKILL_FRAMES and D4_SKILL_EXPORT"]
fn assignment_routes_with_and_without_hover_and_drops_unseen_slots() {
    let build = load();
    let variant = &build.variants[4];
    let mut reader = Reader::default();
    let mut tracker = SceneTracker::default();
    let class = Some("Barbarian");
    let mut feedback = Feedback::default();
    for name in ["assign", "assign-kick"] {
        let mut data = pixels(name);
        let f = frame(&data);
        let page = scene(&f);
        assert_eq!(page, Scene::Assignment);
        tracker.observe(page);
        if name == "assign" {
            assert_eq!(tracker.actionable(), Scene::Idle);
        }
        assert!(reader.read(&f, variant, None).is_none());
        assert!(reader.read(&f, variant, Some("Rogue")).is_none());
        let view = reader.read(&f, variant, class).unwrap();
        println!(
            "{name}: {:?} {:?}",
            view.summary(variant),
            view.marks(variant).collect::<Vec<_>>()
        );
        assert_eq!(
            view.summary(variant).unwrap(),
            "技能栏 4/6 同位 · 战吼 3→2 · 挑战怒吼 2→3"
        );
        assert_eq!(
            view.marks(variant).collect::<Vec<_>>(),
            [(1238, 2), (1154, 3)]
        );
        feedback.assignment = Some(view);
        assert!(!feedback.visible_in(page, false, false));
        assert!(!feedback.visible_in(page, true, true));
        assert!(!feedback.visible_in(Scene::Equipment, true, false));
        let other = &build.variants[0];
        assert!(reader
            .read(&f, other, class)
            .unwrap()
            .summary(other)
            .unwrap()
            .contains("钢铁之肤 未装"));
        assert_eq!(reader.read(&f, variant, class), Some(view));
        for y in 1300..1380 {
            data[(y * 2560 + 1115) * 4..(y * 2560 + 1194) * 4].fill(0);
        }
        let f = frame(&data);
        let partial = reader.read(&f, variant, class).unwrap();
        assert_eq!(partial.marks(variant).collect::<Vec<_>>(), [(1238, 2)]);
        assert_eq!(
            partial.summary(variant).unwrap(),
            "技能栏 4/6 同位 · 战吼 3→2 · 1 项待确认"
        );
        assert!(!reader
            .read(&f, other, class)
            .unwrap()
            .summary(other)
            .unwrap()
            .contains("未装"));
        data[1300 * 2560 * 4..].fill(0);
        assert!(reader.read(&frame(&data), variant, class).is_none());
    }
    assert!(feedback.visible_in(tracker.actionable(), true, false));
    for name in [
        "tree-side",
        "tree-full",
        "tree-defense",
        "tree-rally",
        "tree-unlearned",
        "pad-paragon-34",
    ] {
        let data = pixels(name);
        let f = frame(&data);
        let page = scene(&f);
        assert_ne!(page, Scene::Assignment);
        assert!(reader.read(&f, variant, class).is_none());
        tracker.observe(page);
        assert!(!feedback.visible_in(tracker.actionable(), true, false));
    }
    let mut data = pixels("assign");
    for y in 1120..1200 {
        data[(y * 2560 + 1020) * 4..(y * 2560 + 1110) * 4].fill(0);
    }
    assert!(!assignment::page(&frame(&data)));
    assert!(reader.read(&frame(&data), variant, class).is_none());
}

#[test]
#[ignore = "Windows Direct2D with D4_SKILL_FRAMES and D4_SKILL_EXPORT"]
fn offscreen_assignment_only_marks_swapped_skills_and_clears_on_exit() {
    use windows::Win32::Graphics::Gdi::GetPixel;
    let build = load();
    let mut layer = Direct2DOverlay::layer(
        2560,
        1440,
        build.variants.iter().map(|v| v.name.clone()).collect(),
    )
    .unwrap();
    layer.variant_idx = 4;
    let target = WindowTarget {
        hwnd: layer.hwnd,
        left: -30000,
        top: -30000,
        width: 2560,
        height: 1440,
    };
    let mut reader = Reader::default();
    for name in ["assign", "assign-kick", "tree-side"] {
        let data = pixels(name);
        let f = frame(&data);
        let assignment = reader.read(&f, &build.variants[4], Some("Barbarian"));
        assert!(layer.render(
            &build,
            &MatchResult::idle(0.),
            target,
            Some(&data),
            None,
            None,
            None,
            [None, None],
            Feedback {
                assignment,
                ..Default::default()
            },
            Some(CharacterClass::Barbarian)
        ));
        let color = |x, y| unsafe { GetPixel(layer.mem_dc, x, y) }.0;
        for x in [1070, 1154, 1238, 1322, 1406, 1490] {
            let marked = name != "tree-side" && matches!(x, 1154 | 1238);
            assert_eq!(
                (1282..1302).any(|y| color(x, y) != 0),
                marked,
                "{name} at {x}"
            );
            for y in [1276, 1305, 1340, 1410] {
                assert_eq!(color(x, y), 0);
            }
        }
        assert_eq!(color(1163, 961), 0);
    }
    layer.set_window_active(false);
}

#[test]
#[ignore = "timing diagnostic, requires D4_SKILL_FRAMES and D4_SKILL_EXPORT"]
fn static_assignment_cost() {
    use std::{hint::black_box, time::Instant};
    let build = load();
    let variant = &build.variants[4];
    let data = pixels("assign");
    let other = pixels("tree-side");
    let f = frame(&data);
    let g = frame(&other);
    let read = |r: &mut Reader| r.read(black_box(&f), variant, Some("Barbarian")).unwrap();
    let mut reader = Reader::default();
    let expected = read(&mut reader);
    let sample = |name: &str, times: usize, check: &mut dyn FnMut()| {
        let mut samples = Vec::new();
        for _ in 0..32 {
            let t = Instant::now();
            for _ in 0..times {
                check();
            }
            samples.push(t.elapsed().as_nanos() as u64 / times as u64);
        }
        samples.sort_unstable();
        println!("{name} ns p50={} p95={}", samples[15], samples[30]);
    };
    sample("unrelated page", 4096, &mut || {
        assert!(!assignment::page(black_box(&g)))
    });
    sample("reuse", 64, &mut || assert_eq!(read(&mut reader), expected));
    sample("new reader", 1, &mut || {
        assert_eq!(read(&mut Reader::default()), expected)
    });
}
