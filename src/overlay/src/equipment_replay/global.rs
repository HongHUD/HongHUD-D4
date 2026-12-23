//! Global tooltip replay. Keep input separate from scene detection: these
//! frames do not need a paper doll, a matching pointer or a visible HUD.
use super::*;
use crate::affix_card::CardLocator;

fn chat_tooltip(red: bool) -> image::RgbaImage {
    let source = screenshot("25cq-helm.png");
    let mut image = image::RgbaImage::from_pixel(2560, 1600, image::Rgba([40, 44, 46, 255]));
    let card = image::imageops::crop_imm(&source, 1230, 0, 664, 1350);
    image::imageops::replace(&mut image, &*card, 74, 112);
    if red {
        for (x, y, p) in image.enumerate_pixels_mut() {
            let edge = x.min(2559 - x).min(y.min(1599 - y));
            let tint = 108u32.saturating_sub(edge / 4);
            p[2] = p[2].saturating_add(tint as u8);
            for c in &mut p.0[..2] {
                *c = (*c as u32 * (512 - tint) / 512) as u8;
            }
        }
    }
    image
}

#[test]
fn global_rails_cover_single_pair_and_controller_and_reject_banners_and_menus() {
    let mut locator = CardLocator::default();
    for (file, n) in [
        ("25cq-pants.png", 1),
        ("25cq-helm.png", 1),
        ("ring-compare-tabs.png", 0),
        ("blacksmith-salvage.png", 0),
        ("controller-inventory.jpg", 2),
        ("controller-stash.jpg", 2),
        ("warehouse-stash.png", 0),
        ("warehouse-town.png", 0),
        ("spirit-brazier.png", 0),
        ("war-plans.png", 0),
        ("class/window-gear.png", 2),
        ("class/window-tree.png", 0),
        ("paragon/root.jpg", 0),
        ("equipment/chest-leg.png", 2),
        ("equipment/chest-rare.png", 2),
        ("equipment/eternal-flail.png", 2),
        ("equipment/eternal-hammer.png", 1),
        ("equipment/eternal-helm.png", 1),
        ("equipment/eternal-pants.png", 1),
        ("equipment/helm-combo.png", 2),
        ("equipment/helm-equipped.png", 1),
        ("equipment/inventory-moved.png", 0),
        ("equipment/inventory-restored.png", 0),
        ("equipment/pants-rubies.png", 2),
        ("equipment/set-damage.png", 2),
    ] {
        let image = screenshot(file);
        let size = (image.width() as usize, image.height() as usize);
        let t = Instant::now();
        let global = locator.find_global(image.as_raw(), size, -1);
        println!("{file} {size:?} us={} {global:?}", t.elapsed().as_micros());
        assert_eq!(
            global.map_or(0, |cards| 1 + usize::from(cards.equipped.is_some())),
            n,
            "{file}"
        );
    }
    for red in [false, true] {
        let image = chat_tooltip(red);
        let cards = locator
            .find_global(image.as_raw(), (2560, 1600), -1)
            .expect("left chat tooltip");
        assert!(
            cards.equipped.is_none() && (cards.hovered.x - 104).abs() < 28,
            "{cards:?}"
        );
    }
}

#[test]
fn a_power_line_needs_only_a_short_confirmation_and_cannot_be_replaced_by_plain_rails() {
    use crate::capture::CapturePace;
    use crate::runtime::schedule::CardTask;
    let mut image = chat_tooltip(true);
    let mut locator = CardLocator::default();
    let mut scanner = affix::AffixScanner::new(Path::new("../../data"), false);
    let mut pace = CapturePace::default();
    let targets = [serde_json::from_value(serde_json::json!({
        "slot":"头盔", "name":"目标头盔", "labels":[], "unresolved":0
    }))
    .unwrap()];
    let mut sample = |image: &image::RgbaImage, fresh| {
        let f = paragon::Frame {
            pixels: image.as_raw(),
            width: 2560,
            height: 1600,
        };
        CardTask::Global(&targets)
            .run(
                &mut scanner,
                &f,
                (-1, -1),
                fresh,
                None,
                &mut pace,
                Instant::now(),
            )
            .card_due
    };
    assert!(sample(&image, true));
    assert!(!sample(&image, false));
    // Cover only the item power line, leave all border and interior evidence.
    for y in 112 + 291..112 + 339 {
        for x in 145..376 {
            image.put_pixel(x, y, image::Rgba([24, 24, 24, 255]));
        }
    }
    assert!(locator
        .find::<true>(image.as_raw(), (2560, 1600), -1)
        .is_some());
    assert!(locator
        .find_global(image.as_raw(), (2560, 1600), -1)
        .is_none());
    drop(sample);
    scanner.clear();
    let f = paragon::Frame {
        pixels: image.as_raw(),
        width: 2560,
        height: 1600,
    };
    assert!(
        !CardTask::Global(&targets)
            .run(
                &mut scanner,
                &f,
                (-1, -1),
                true,
                None,
                &mut pace,
                Instant::now()
            )
            .card_due
    );
    assert_eq!(scanner.scans_started(), 0);
}

#[test]
fn global_chat_cards_follow_client_height_across_aspect_ratios() {
    let image = chat_tooltip(true);
    let source = image::imageops::crop_imm(&image, 74, 112, 664, 1350);
    let mut locator = CardLocator::default();
    for (w, h) in [
        (1280, 720),
        (1680, 1050),
        (2560, 1080),
        (3440, 1440),
        (3840, 2160),
    ] {
        let mut dest = image::RgbaImage::from_pixel(w, h, image::Rgba([40, 44, 46, 255]));
        let resize = |v| (v * h + 800) / 1600;
        let card = image::imageops::resize(
            &*source,
            resize(664),
            resize(1350),
            image::imageops::FilterType::Triangle,
        );
        image::imageops::replace(&mut dest, &card, resize(74) as i64, resize(112) as i64);
        let found = locator.find_global(dest.as_raw(), (w as usize, h as usize), -1);
        assert!(
            found
                .is_some_and(|c| c.equipped.is_none()
                    && c.hovered.x.abs_diff(resize(104) as i32) <= resize(32)),
            "{w}x{h}: {found:?}"
        );
    }
}

#[test]
#[ignore = "requires packaged ONNX Runtime"]
fn global_ocr_handles_red_warning_dual_highlights_and_immediate_revocation() {
    let mut scanner = affix::AffixScanner::new(Path::new("../../data"), false);
    let targets = [GearAffixes {
        slot: "头盔".into(),
        name: "路西昂之冠".into(),
        item_power: None,
        effects: None,
        unresolved: 0,
        labels: [
            "生命上限",
            "力量",
            "点智力",
            "冷却时间缩减",
            "护甲值",
            "点全元素抗性",
            "资源消耗减免",
        ]
        .map(str::to_string)
        .to_vec(),
    }];
    for (image, count) in [
        (chat_tooltip(true), 1),
        (screenshot("equipment/helm-combo.png"), 2),
    ] {
        let size = (image.width() as usize, image.height() as usize);
        let start = Instant::now();
        loop {
            scanner.update_global(image.as_raw(), size, &targets, true, None);
            let views = scanner.views();
            if views.iter().flatten().count() == count {
                for view in views.iter().flatten() {
                    println!(
                        "{count} {}: {:?} {:?} {}ms",
                        view.title,
                        view.highlighted_rows().count(),
                        view.missing,
                        start.elapsed().as_millis()
                    );
                    assert_eq!(view.target_index, 0);
                    assert!(view.highlighted_rows().count() > 0, "{}", view.title);
                }
                if count == 1 {
                    assert_eq!(views[0].unwrap().title, "路西昂之冠");
                }
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{} {:?} {:?}",
                count,
                scanner.card_status(),
                scanner.issue()
            );
            thread::sleep(Duration::from_millis(6));
        }
        let next = screenshot("25cq-pants.png");
        scanner.update_global(next.as_raw(), (2560, 1600), &targets, true, None);
        assert!(scanner.views().iter().all(Option::is_none));
        let deadline = Instant::now() + Duration::from_secs(8);
        while scanner.card_status()[0] != affix::CardStatus::NoTarget {
            scanner.update_global(next.as_raw(), (2560, 1600), &targets, true, None);
            assert!(scanner.views().iter().all(Option::is_none));
            assert!(Instant::now() < deadline, "{:?}", scanner.card_status());
            thread::sleep(Duration::from_millis(6));
        }
        scanner.clear();
    }
}

// Optional offline corpus. Use a caller-supplied list of image paths to keep
// private captures, draft labels and review tooling out of the executable.
#[test]
#[ignore = "requires D4_SCENE_REPLAY (JSON array of [id, image path])"]
fn external_scene_candidates() {
    let cases: Vec<(usize, std::path::PathBuf)> = serde_json::from_slice(
        &std::fs::read(std::env::var_os("D4_SCENE_REPLAY").unwrap()).unwrap(),
    )
    .unwrap();
    assert!(!cases.is_empty());
    let mut locator = CardLocator::default();
    let mut reader = crate::skill_progress::identity::Reader::default();
    for (i, path) in cases {
        let mut image = image::load_from_memory(&std::fs::read(path).unwrap())
            .unwrap()
            .to_rgba8();
        for p in image.pixels_mut() {
            p.0.swap(0, 2);
        }
        let (width, height) = (image.width() as usize, image.height() as usize);
        let pixels = image.as_raw();
        let frame = paragon::Frame {
            pixels,
            width,
            height,
        };
        let Some(class) = ClassFrame::new(pixels, width, height) else {
            continue;
        };
        let t = Instant::now();
        let page = scene::classify(&frame, class);
        let page_us = t.elapsed().as_micros();
        let t = Instant::now();
        let found = locator.find_global(pixels, (width, height), -1);
        let micros = t.elapsed().as_micros();
        let rect = |r: crate::matcher::RectI| [r.x, r.y, r.w, r.h];
        let pair = found.map(|c| (rect(c.hovered), c.equipped.map(rect)));
        let vote = reader.read(pixels, width, height);
        let pad = crate::ui_layout::shoulder_tabs(&frame);
        let emblem = class.class_tab().map(|owner| owner.id());
        let wheel = crate::talisman::tab(&frame);
        let focus = (pad && wheel)
            .then(|| crate::talisman::controller_focus(&frame))
            .flatten();
        let merc = crate::mercenary_panel::tab(&frame);
        let t = Instant::now();
        let panel_class = if std::env::var_os("D4_REPLAY_PANEL_CLASS").is_some()
            && emblem.is_none()
            && vote == crate::skill_progress::identity::Vote::NoIcon
        {
            match page {
                scene::Scene::SkillTree(view) => {
                    crate::matcher::identify_class(&frame, view, || false)
                }
                scene::Scene::Paragon(field) => paragon::identify_class(&frame, field),
                _ => None,
            }
        } else {
            None
        };
        let panel_us = t.elapsed().as_micros();
        println!(
            "REPLAY {}",
            serde_json::json!({"id":i,"scene":format!("{page:?}"),"card_pair":pair,
            "panel_class":panel_class.map(|answer|answer.hero.id()),"panel_us":panel_us,"page_us":page_us,
            "pad":pad,"emblem":emblem,"wheel":wheel,"focus":focus,"merc":merc,"worn":locator.lone_equipped_banner(),"bar":format!("{vote:?}"),"us":micros})
        );
    }
}

/// Include lookalike frames even if the scene gate would normally suppress
/// them. This exercises the actual asynchronous OCR and both card slots.
#[test]
#[ignore = "requires D4_NON_ITEM_REPLAY, the desktop export and packaged ORT"]
fn non_equipment_descriptions_never_open_the_guide() {
    let cases: Vec<(usize, std::path::PathBuf)> = serde_json::from_slice(
        &std::fs::read(std::env::var_os("D4_NON_ITEM_REPLAY").unwrap()).unwrap(),
    )
    .unwrap();
    assert!(!cases.is_empty());
    let root = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let raw = std::fs::read(root.join("25BM-5.json")).unwrap();
    let selection: Selection = serde_json::from_slice(&raw).unwrap();
    let build = selection.build.with_item_power();
    let targets = &build.variants[selection.variant].gear_affixes;
    assert!(targets.len() >= 10);
    let mut scanner = affix::AffixScanner::new(Path::new("../../data"), false);
    scanner.set_build(&build, vec![]);
    // A real positive control distinguishes an unavailable OCR model from
    // a rejected non-item header. A non-item can legitimately fail to parse.
    let helmet = chat_tooltip(false);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        scanner.update_global(helmet.as_raw(), (2560, 1600), targets, true, None);
        if scanner.views()[0].is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "positive control: {:?}",
            scanner.issue()
        );
        thread::sleep(Duration::from_millis(12));
    }
    scanner.clear();
    for (id, path) in cases {
        let mut image = image::load_from_memory(&std::fs::read(path).unwrap())
            .unwrap()
            .into_rgba8();
        for p in image.pixels_mut() {
            p.0.swap(0, 2);
        }
        let size = (image.width() as usize, image.height() as usize);
        let start = Instant::now();
        let before = scanner.scans_started();
        let mut next = start;
        loop {
            let fresh = Instant::now() >= next;
            if fresh {
                next = Instant::now() + Duration::from_millis(34);
            }
            scanner.update_global(image.as_raw(), size, targets, fresh, None);
            assert!(
                scanner.views().iter().all(Option::is_none),
                "unexpected guide on frame {id}"
            );
            assert!(!matches!(
                scanner.issue(),
                Some(affix::AffixIssue::OcrUnavailable)
            ));
            if !scanner.card_status().contains(&affix::CardStatus::Reading) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "timeout {id}");
            thread::sleep(Duration::from_millis(8));
        }
        println!(
            "non-item {id}: {} reads {:?}",
            scanner.scans_started() - before,
            scanner.card_status()
        );
        scanner.clear();
    }
}
