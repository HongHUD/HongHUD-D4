use super::*;
use crate::character_class::ClassFrame;
use crate::feedback::Feedback;
use crate::scene::{self, Scene, SceneTracker};
use std::path::Path;

fn open(file: &str) -> image::RgbaImage {
    let mut img = image::open(Path::new("../../test/fixtures").join(file))
        .unwrap()
        .into_rgba8();
    for p in img.pixels_mut() {
        p.0.swap(0, 2);
    }
    img
}

fn wheel(suffix: &str) -> image::RgbaImage {
    open(&format!("talisman/season-talisman{suffix}.png"))
}

fn frame(img: &image::RgbaImage) -> Frame<'_> {
    Frame {
        pixels: img.as_raw(),
        width: img.width() as usize,
        height: img.height() as usize,
    }
}

fn classify(f: &Frame<'_>) -> Scene {
    scene::classify(f, ClassFrame::new(f.pixels, f.width, f.height).unwrap())
}

#[test]
fn tall_cards_need_the_selected_tab_and_both_visible_wheel_ornaments() {
    for suffix in ["-ancestral", "-ancestral-star"] {
        let img = wheel(suffix);
        let f = frame(&img);
        assert_eq!(classify(&f), Scene::Talisman);
        assert_eq!(example().read(&f).unwrap().locks, 0);
        // The same popup also covers the character title. No remembered
        // page or isolated tab is enough to continue reading it.
        for (x, y, w, h) in [
            (2345, 376, 72, 69),
            (2270, 831, 92, 53),
            (2260, 896, 50, 55),
        ] {
            let mut covered = img.clone();
            for i in x..x + w {
                for j in y..y + h {
                    covered.get_pixel_mut(i, j).0 = [0; 4];
                }
            }
            let f = frame(&covered);
            if tab(&f) {
                assert_eq!(classify(&f), Scene::Unknown);
            }
            assert_ne!(classify(&f), Scene::Talisman);
            assert_ne!(classify(&f), Scene::Equipment);
            assert!(example().read(&f).is_none());
        }
    }
    assert_eq!(classify(&frame(&wheel("-unique"))), Scene::Talisman);
}

fn goal(name: &str, icon: u32, quality: &str) -> Goal {
    Goal {
        name: name.into(),
        icon,
        quality: Some(quality.into()),
        verified: true,
    }
}
fn example() -> Plan {
    Plan {
        slots: [
            Some(goal("稀有赫拉迪姆封印", 3157656910, "Magic")),
            Some(goal("黑暗契约之斐尔", 301615907, "Set")),
            None,
            Some(goal("屠戮之斐尔", 1569344701, "Set")),
            Some(goal("血狂神像", 1332695357, "Unique")),
            Some(goal("屠戮之弗巴", 1569344700, "Set")),
            Some(goal("屠戮之秘络", 1569344702, "Set")),
        ],
    }
}

#[test]
fn wheel_checks_reject_conflicts_but_allow_an_unknown_inscription() {
    let plan = example();
    let goal = plan.slots[1].as_ref().unwrap();
    let mut view = View { locks: 1 << 2, matched: 0, conflicts: 0 };
    view.observe_member(1, goal, Some("斐尔"));
    view.observe_member(3, goal, Some("弗巴"));
    view.observe_member(4, plan.slots[4].as_ref().unwrap(), Some("秘络"));
    view.observe_member(5, plan.slots[5].as_ref().unwrap(), None);
    assert!(view.confirmed(1, None));
    assert_eq!(view.conflicts, (1 << 3) | (1 << 4));
    let mut card = crate::affix::AffixView::default();
    card.talisman_slot = Some(1);
    assert!(!view.confirmed(1, Some(&card)));
    card.rows.push(Default::default());
    for index in [2, 3, 4, 7] {
        card.talisman_slot = Some(index);
        assert!(!view.confirmed(index, Some(&card)));
        assert!(view.confirmed(1, Some(&card)));
    }
    assert!(!view.confirmed(5, Some(&card)));
    card.talisman_slot = Some(5);
    assert!(view.confirmed(5, Some(&card)));
    assert!(!view.confirmed(5, None));
}

#[test]
fn wheel_checks_bind_the_seal_type_and_the_catalog_inscription() {
    let plan = example();
    let seal = plan.slots[0].as_ref().unwrap();
    assert!(seal.matches(0, "灭绝之抗性赫拉迪姆封印", None, "稀有赫拉迪姆封印"));
    assert!(!seal.matches(0, &seal.name, None, "传奇赫拉迪姆封印"));
    let mut target = plan.slots[1].clone().unwrap();
    assert!(target.matches(1, "屠戮之斐尔", Some("Set"), "先祖套装神符"));
    assert!(!target.matches(1, "屠戮之弗巴", Some("Set"), "套装神符"));
    assert!(!target.matches(7, &target.name, Some("Set"), "套装神符"));
    target.icon = plan.slots[5].as_ref().unwrap().icon;
    assert_eq!(target.member(), None);
    assert!(!target.matches(1, &target.name, Some("Set"), "套装神符"));
    target.verified = false;
    assert!(!target.matches(1, &target.name, Some("Set"), "套装神符"));
}

#[test]
fn ignore_only_the_set_prefix_and_keep_the_literal_slot() {
    let mut plan = example();
    let target = plan.slots[1].as_ref().unwrap();
    assert!(target.matches(1, "屠戮之斐尔", Some("Set"), "套装神符"));
    assert!(!target.matches(1, "屠戮之秘络", Some("Set"), "套装神符"));
    assert!(!target.matches(1, "屠戮之斐尔", Some("Unique"), "暗金神符"));
    assert!(!target.matches(0, "屠戮之斐尔", Some("Set"), "套装神符"));
    let img = wheel("");
    let f = frame(&img);
    assert_eq!(plan.read(&f).unwrap().matched, 0b1101010);
    plan.slots.swap(5, 6);
    assert_eq!(plan.read(&f).unwrap().matched, 0b0001010);
    plan.slots[3] = Some(goal("血狂神像", 1332695357, "Unique"));
    assert_eq!(plan.read(&f).unwrap().matched, 2);
    assert_eq!(plan.hover((2560, 1440), (2266, 415)), None);
    assert_eq!(plan.hover((2560, 1440), (2314, 1010)), None);
    assert_eq!(plan.hover((3440, 1440), (2087 + 880, 317)), Some(1));
    assert_eq!(plan.hover((1280, 720), (1044, 256)), Some(0));
}

#[test]
fn lock_evidence_is_local_and_never_equals_equipment() {
    let plan = example();
    for suffix in [
        "",
        "-lock",
        "-top",
        "-seal-clean",
        "-wide",
        "-compare",
        "-seals",
    ] {
        let img = wheel(suffix);
        let f = frame(&img);
        assert_eq!(classify(&f), Scene::Talisman, "{suffix}");
        let view = plan.read(&f).unwrap();
        if suffix == "-compare" {
            assert_eq!(view.locks, 0);
        } else if suffix == "-seals" {
            assert!(!tab(&f));
            assert_eq!(view.lock_centers().collect::<Vec<_>>(), [(2266, 415)]);
        } else {
            assert_eq!(
                view.lock_centers().collect::<Vec<_>>(),
                [(2266, 415), (2088, 712)]
            );
        }
        let feedback = Feedback {
            talisman: Some(view),
            ..Default::default()
        };
        assert!(feedback.visible_in(Scene::Talisman, true, false));
        assert!(!feedback.visible_in(Scene::Talisman, true, true));
        assert!(!feedback.visible_in(Scene::Talisman, false, false));
        assert!(!feedback.visible_in(Scene::Equipment, true, false));
        assert!(!feedback.visible_in(Scene::Unknown, true, false));
        assert!(!Feedback::default().visible_in(Scene::Talisman, true, false));
    }
}

#[test]
fn partial_occlusion_and_page_changes_withdraw_old_hints() {
    let plan = example();
    let mut img = wheel("");
    let mut tracker = SceneTracker::default();
    let initial = classify(&frame(&img));
    tracker.observe(initial);
    tracker.observe(initial);
    assert_eq!(tracker.actionable(), Scene::Talisman);
    // Cover one shackle and then the other lock's lower body.
    for (x, y, locks) in [(2250, 391, 1 << 4), (2070, 714, 0)] {
        for i in x..x + 36 {
            for j in y..y + 23 {
                img.get_pixel_mut(i, j).0 = [0; 4];
            }
        }
        assert_eq!(plan.read(&frame(&img)).unwrap().locks, locks);
    }
    for x in 2010..2130 {
        for y in 193..232 {
            img.get_pixel_mut(x, y).0 = [0; 4];
        }
    }
    // Like the sixth column comparison, the crown alone is obscured.
    assert_eq!(classify(&frame(&img)), Scene::Talisman);
    for x in 2350..2415 {
        for y in 381..440 {
            img.get_pixel_mut(x, y).0 = [0; 4];
        }
    }
    let f = frame(&img);
    assert!(tab(&f));
    assert_eq!(classify(&f), Scene::Unknown);
    assert!(plan.read(&f).is_none());
    tracker.observe(classify(&f));
    assert_eq!(tracker.actionable(), Scene::Idle);
    assert!(plan
        .read(&Frame {
            pixels: &[],
            width: 2560,
            height: 1440
        })
        .is_none());
    assert!(plan
        .read(&Frame {
            pixels: f.pixels,
            width: 2048,
            height: 1152
        })
        .is_none());
}

#[test]
fn other_character_tabs_never_show_the_wheel() {
    for file in [
        "equipment/inventory-restored.png",
        "equipment/helm-combo.png",
        "mercenary/eternal-mercenary.png",
        "controller-inventory.jpg",
        "controller-stash.jpg",
        "war-plans.png",
        "temper/temper-defense.png",
    ] {
        let img = open(file);
        let f = frame(&img);
        assert!(!tab(&f), "{file}");
        assert!(example().read(&f).is_none(), "{file}");
        assert_ne!(classify(&f), Scene::Talisman, "{file}");
    }
}

#[test]
#[ignore = "55 public selections in D4_IMPORT_EXPORT"]
fn all_selected_talismans_and_partial_targets() {
    let root = std::env::var_os("D4_IMPORT_EXPORT").unwrap();
    let img = wheel("");
    let f = frame(&img);
    let mut counts = [0; 4];
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let mut selection: crate::desktop_session::Selection =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let i = selection.variant;
        let build = &mut selection.build;
        counts[0] += 1;
        let Some(plan) = Plan::new(build, i) else {
            counts[1] += 1;
            continue;
        };
        let view = plan.read(&f).unwrap();
        counts[2] += usize::from(plan.slots[0].is_some());
        counts[3] += plan.slots[1..].iter().flatten().count();
        if build.bd == "25BM" && i == 4 {
            assert_eq!(plan.slots[0].as_ref().unwrap().name, "先祖赫拉迪姆封印");
            let other = Plan::new(build, 1).unwrap();
            for name in ["焚炉", "命运之拳", "血狂神像"] {
                assert!(other.slots.iter().flatten().any(|s| s.name == name));
            }
            assert_ne!(plan.slots, other.slots);
            // Swapping website slots never moves a physical lock.
            let raw = build.variants[i]
                .source
                .as_mut()
                .unwrap()
                .fields
                .get_mut("charms")
                .unwrap();
            raw.as_array_mut().unwrap().swap(1, 2);
            let swapped = Plan::new(build, i).unwrap();
            assert_eq!(swapped.slots[1], plan.slots[2]);
            assert_eq!(swapped.read(&f).unwrap().locks, view.locks);
            let raw = build.variants[i]
                .source
                .as_mut()
                .unwrap()
                .fields
                .get_mut("charms")
                .unwrap();
            raw[0]["icon"] = serde_json::json!(0);
            let broken = Plan::new(build, i).unwrap();
            assert!(broken.slots[0].is_none());
            assert_eq!(broken.slots[1..].iter().flatten().count(), 6);
            build.source = None;
            assert!(Plan::new(build, i).is_none());
        }
    }
    assert_eq!(counts, [55, 7, 48, 270]);
}

#[test]
fn wheel_and_locks_survive_panel_resizing() {
    let original = wheel("");
    for (w, h) in [
        (1280, 720),
        (1600, 900),
        (1920, 1080),
        (2560, 1351),
        (3440, 1440),
        (3840, 2160),
    ] {
        let im = crate::ui_layout::scaled_panel(&original, Anchor::Right, w, h);
        let f = frame(&im);
        assert!(
            tab(&f),
            "missing tab {w}x{h} {:?}",
            crate::ui_layout::bag_scores(&f)
        );
        assert_eq!(classify(&f), Scene::Talisman, "{w}x{h}");
        let result = example().read(&f).unwrap();
        assert_eq!(result.locks, (1 << 2) | (1 << 4), "{w}x{h}");
    }
}

// Draw test shapes independently of the 48 atlas samples. A seal has a
// round focus ring. Other sockets have straight rails and inset corners.
fn contour(img: &mut image::RgbaImage, index: usize, color: [u8; 4]) {
    let (cx, cy) = SLOTS[index];
    for dv in -67..=67i32 {
        for du in -67..=67i32 {
            let (x, y) = (du.abs(), dv.abs());
            let selected = if index == 0 {
                (54 * 54..=58 * 58).contains(&(x * x + y * y))
            } else {
                ((50..=54).contains(&x) && y <= 41)
                    || ((60..=64).contains(&y) && x <= 32)
                    || (x >= 30 && y >= 39 && x <= 54 && y <= 64 && (90..=96).contains(&(x + y)))
            };
            if selected {
                img.put_pixel((cx + du) as u32, (cy + 3 + dv) as u32, image::Rgba(color));
            }
        }
    }
}

fn add_shoulders(img: &mut image::RgbaImage) {
    for x in [2497, 2084] {
        for dy in 28..=50 {
            for dx in 0..36 {
                let value = if (12..=20).contains(&dx) { 25 } else { 235 };
                img.put_pixel(x + dx, dy, image::Rgba([value, value, value, 255]));
            }
        }
    }
}

#[test]
fn ordinary_chat_card_reader_is_available_away_from_the_selected_charm() {
    use crate::runtime::schedule::CardTask;
    let gear: crate::build_data::GearAffixes = serde_json::from_value(serde_json::json!({
        "slot":"头盔", "name":"测试", "labels":[],"unresolved":0
    }))
    .unwrap();
    let targets = std::slice::from_ref(&gear);
    let plan = std::sync::Arc::new(example());
    let background = wheel("");
    let image = frame(&background);
    let route = |pointer| {
        let wheel = plan.focus(&image, pointer).map(|slot| (&plan, slot));
        CardTask::select(crate::runtime::WorkMode::Talisman, targets, wheel)
            .at_pointer(&image, pointer, None)
            .with_global(crate::runtime::schedule::CardPolicy::AllowGlobal, targets)
    };
    assert!(matches!(route((160, 880)), CardTask::Global(_)));
    assert!(matches!(route(SLOTS[1]), CardTask::Talisman(..)));
    assert!(matches!(route(SLOTS[4]), CardTask::Global(_)));
}

#[test]
fn wheel_uses_a_unique_controller_outline_instead_of_a_resting_pointer() {
    let plan = example();
    let mut background = wheel("");
    assert_eq!(plan.focus(&frame(&background), SLOTS[1]), Some(1));
    assert_eq!(plan.focus(&frame(&background), SLOTS[4]), None);
    add_shoulders(&mut background);
    assert!(crate::ui_layout::shoulder_tabs(&frame(&background)));
    assert_eq!(plan.focus(&frame(&background), SLOTS[1]), None);
    let white = [226, 234, 239, 255];
    for i in [1, 2, 3, 4, 5, 6, 0] {
        let mut img = background.clone();
        contour(&mut img, i, white);
        assert_eq!(controller_focus(&frame(&img)), Some(i), "outline {i}");
        assert_eq!(
            plan.focus(&frame(&img), SLOTS[1]),
            (!matches!(i, 2 | 4)).then_some(i),
            "slot {i}"
        );
        contour(&mut img, if i == 1 { 5 } else { 1 }, white);
        assert_eq!(plan.focus(&frame(&img), SLOTS[1]), None, "ambiguous {i}");
    }
    for color in [[13, 210, 145, 255], [44, 140, 255, 255]] {
        let mut img = background.clone();
        contour(&mut img, 0, color);
        contour(&mut img, 1, color);
        assert_eq!(controller_focus(&frame(&img)), None);
    }
    let mut no_target = wheel("-compare");
    add_shoulders(&mut no_target);
    contour(&mut no_target, 2, white);
    assert_eq!(controller_focus(&frame(&no_target)), Some(2));
    assert_eq!(plan.focus(&frame(&no_target), SLOTS[1]), None);
    // Returning to the bag must withdraw a previously valid selection.
    assert_eq!(plan.focus(&frame(&background), SLOTS[3]), None);
}
