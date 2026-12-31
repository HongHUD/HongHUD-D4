use super::*;

#[test]
fn mechanic_reader_follows_only_the_selected_guide_and_variant() {
    use crate::{character_class::CharacterClass, scene::Scene, BuildData};
    use serde_json::{json, Value};

    let catalog: Value =
        serde_json::from_str(include_str!("../../../../test/fixtures/class-mechanics.json")).unwrap();
    let mut classes = std::collections::HashSet::new();
    let mut empty = 0;
    for entry in catalog["plans"].as_array().unwrap() {
        let variants = entry["variants"].as_array().unwrap().iter().map(|source| {
            json!({"name":"方案","nodes":[],"totalPoints":0,"source":source})
        }).collect::<Vec<_>>();
        let mut build: BuildData = serde_json::from_value(json!({
            "bd":entry["bd"],"class":entry["char"],"title":"实测",
            "source":{"version":1,"revision":entry["revision"],"catalogs":catalog["catalogs"],"issues":[]},
            "classCatalog":{"char":entry["char"],"expertise":catalog["expertise"],"skills":catalog["skills"]},
            "variants":variants,
        })).unwrap();
        build = build.with_class_hints();
        let class = build.guide_class().unwrap();
        assert_eq!(class.id(), entry["char"].as_str().unwrap());
        classes.insert(class.id());
        for index in 0..build.variants.len() {
            let plans = Plans::new(&build, index);
            assert_eq!(plans.guide_class, Some(class));
            let dedicated = matches!(class, CharacterClass::Barbarian | CharacterClass::Sorcerer | CharacterClass::Warlock);
            if build.class_hint(index).is_none() {
                empty += 1;
            }
            let tab = (!dedicated && build.class_hint(index).is_some()).then_some(class);
            assert_eq!(plans.mechanic_tab(), tab);
            assert_eq!(plans.needs_page_reader(Scene::Expertise),
                class == CharacterClass::Barbarian && !plans.mechanics.goals.is_empty());
            for cached in CharacterClass::ALL {
                assert_eq!(plans.visible_mechanic(Scene::Mechanic(cached)), tab.filter(|&c| c == cached));
                assert_eq!(plans.needs_page_reader(Scene::Mechanic(cached)), tab == Some(cached));
            }
            assert_eq!(plans.visible_mechanic(Scene::Equipment), None);
        }
        for unknown in ["", "Unknown"] {
            build.class_name = unknown.into();
            let plans = Plans::new(&build, 0);
            assert!(plans.guide_class.is_none() && plans.mechanic_tab().is_none());
        }
    }
    assert_eq!(classes.len(), CharacterClass::ALL.len());
    assert_eq!(empty, 1);
}

#[test]
fn skill_tree_search_requires_resolved_targets_in_this_variant() {
    use crate::{matcher::ViewKind, scene::Scene, BuildData};
    let mut build = BuildData::load(std::path::Path::new("../../test/fixtures/build_25BM.json")).unwrap();
    let view = Scene::SkillTree(ViewKind::Panel);
    assert!(Plans::new(&build, 0).needs_page_reader(view));
    build.variants[0].unmatched = 1;
    assert!(!Plans::new(&build, 0).needs_page_reader(view));
    build.variants[0].unmatched = 0;
    build.variants[0].nodes.clear();
    let plans = Plans::new(&build, 0);
    assert!(!plans.skill_tree && !plans.needs_page_reader(view));
    assert!(plans.needs_page_reader(Scene::Assignment));
    assert!(Plans::new(&build, 1).needs_page_reader(view));
    // This legacy snapshot has only skills. An unknown class cannot make
    // the highlighter appear available when it cannot read those targets.
    for missing in ["", "Unknown"] {
        build.class_name = missing.into();
        let plans = Plans::new(&build, 1);
        assert!(!plans.needs_page_reader(view));
        assert!(!plans.has_targets);
    }
}

#[test]
fn visibility_requires_all_three_inputs() {
    for bits in 0..8 {
        let mut visibility = Visibility::new(bits & 1 != 0);
        visibility.update(bits & 2 != 0, bits & 4 != 0);
        assert_eq!(visibility.enabled(), bits == 7);
    }
}

// Replay cropped and full captures in the same order as the player changes panels.
// Each repeat below represents a separate capture, not another loop tick.
#[test]
fn real_panel_sequence_revokes_then_reconfirms_equipment() {
    use crate::{character_class::ClassFrame, paragon::Frame, scene};
    let mut tracker = scene::SceneTracker::default();
    for (file, confirmed) in [
        ("controller-inventory.jpg", WorkMode::Equipment),
        ("controller-stash.jpg", WorkMode::Equipment),
        ("blacksmith-compare.jpg", WorkMode::Equipment),
        ("warehouse-town.png", WorkMode::Idle),
    ] {
        let mut img = image::open(std::path::Path::new("../../test/fixtures").join(file))
            .unwrap()
            .into_rgba8();
        for pixel in img.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let frame = Frame {
            pixels: img.as_raw(),
            width: img.width() as usize,
            height: img.height() as usize,
        };
        for expected in [WorkMode::Idle, confirmed] {
            let class = ClassFrame::new(frame.pixels, frame.width, frame.height).unwrap();
            tracker.observe_frame(scene::classify(&frame, class), Some(class));
            assert_eq!(
                WorkMode::select(tracker.actionable(), true, false),
                expected,
                "{file}"
            );
        }
    }
}

#[test]
fn legal_empty_variant_suspends_guidance_without_erasing_the_choice() {
    let build: crate::BuildData = serde_json::from_value(serde_json::json!({
        "bd":"fixture", "title":"visibility", "class":"Spiritborn",
        "variants":[{"name":"A","totalPoints":0,"nodes":[]},
        {"name":"B","totalPoints":0,"nodes":[],"gearAffixes":[
            {"slot":"护符","name":"测试","labels":[],"unresolved":0}]}]
    }))
    .unwrap();
    let mut build = build
        .with_item_power()
        .with_class_hints()
        .with_skill_plans();
    let targets = [0, 1].map(|i| {
        build.validate_selection(i).unwrap();
        Plans::new(&build, i).has_targets
    });
    assert_eq!(targets, [false, true]);
    build.class_name.clear();
    assert!(Plans::new(&build, 1).has_targets, "generic equipment remains available");
    let mut v = Visibility::new(true);
    for idx in [1, 0, 1] {
        v.update(true, targets[idx]);
        assert_eq!(v.enabled(), idx == 1);
    }
    v.toggle();
    for idx in [0, 1, 0] {
        v.update(true, targets[idx]);
        assert!(!v.enabled());
    }
    v.toggle(); // F9 while there is no guidance
    assert!(v.requested() && !v.enabled());
    v.update(false, targets[1]); // invalid replacement
    assert!(!v.enabled());
    v.update(true, targets[1]);
    assert!(v.enabled());
    v.request(false); // explicit desktop selection wins
    assert!(!v.enabled());
}
