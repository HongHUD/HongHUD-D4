use super::*;
use image::{imageops, RgbaImage};

#[test]
fn navigation_revokes_only_on_other_tabs_or_close() {
    let view = WarplanView {
        branch: Some(UNDERCITY.into()),
        ..Default::default()
    };
    assert!(!view.leaving(1671, 116, 2048, 1152));
    assert!(!view.leaving(1671, 870, 2048, 1152));
    assert!(view.leaving(1519, 116, 2048, 1152));
    assert!(view.leaving(912, 99, 2560, 1440));
    assert!(view.leaving(2531, 99, 2560, 1440));
}

#[test]
fn navigation_respects_the_current_activity_container() {
    for sidebar in [true, false] {
        for (i, (key, _, _)) in TABS.iter().enumerate() {
            let view = WarplanView {
                branch: Some((*key).to_owned()),
                sidebar,
                ..Default::default()
            };
            // Tab ends and gaps are expressed in the same local units as
            // the colour probe. Check both recorded layouts, no pixels.
            let center = activity_tab(i, sidebar);
            for dx in [-26, -23, 0, 23, 26] {
                let x = 2560 + ((center + dx) as f32 * 1.2).round() as i32;
                assert!(!view.leaving(x, (TAB_Y as f32 * 1.2).round() as i32, 2560, 1440));
            }
        }
    }
}

fn screenshot() -> RgbaImage {
    let mut image = image::load_from_memory(include_bytes!("../../../../test/fixtures/war-plans.png"))
        .unwrap()
        .into_rgba8();
    for p in image.pixels_mut() {
        p.0.swap(0, 2);
    }
    image
}

fn frame(image: &RgbaImage) -> Frame<'_> {
    Frame {
        pixels: image.as_raw(),
        width: image.width() as usize,
        height: image.height() as usize,
    }
}

fn sample() -> BuildData {
    // 74415 catalog positions and 25BM/5 allocation. IDs have meaning
    // only inside a branch; a reused ID is present in the next variant.
    let nodes = [
        (549, 0, 1680),
        (550, -1600, 720),
        (560, -2400, 240),
        (562, -800, -720),
        (563, 800, -720),
        (565, 0, -1200),
        (688, 1600, -240),
        (690, 2400, 240),
        (692, -1600, -240),
        (705, 1600, 720),
        (712, 0, -240),
        (551, 0, 720),
    ]
    .map(|(id, x, y)| {
        serde_json::json!({
            "id":id, "type": if id == 565 {"root"} else {"passive"},
            "x":x,"y":y,"name":"同名","ranks":1
        })
    });
    let plan = |value| {
        serde_json::json!({
            "name":"示例", "nodes":[], "totalPoints":0, "source":{"number":1,"warplan":value}
        })
    };
    serde_json::from_value(serde_json::json!({
        "bd":"25BM","title":"战争计划",
        "warplanCatalog":[{
            "key":UNDERCITY,"name":"幽暗之城","icon":4105356248u32,"rootIcon":2793364208u32,
            "maxPoints":7, "rulesVersion":2, "nodes":nodes,
            "edges":[[563,688],[692,562],[565,712],[688,690],[705,690],[562,565],
                [560,692],[560,550],[712,551],[549,551],[565,563]]
        }],
        "variants":[
            plan(serde_json::json!({"Warplans_Undercity":{"549":1,"551":1,"560":1,"562":1,"563":1,"692":1,"712":1}})),
            plan(serde_json::json!({"Warplans_BossLair":{"562":1}})),
            plan(serde_json::json!({"Warplans_Undercity":{"688":1}}))
        ]
    })).unwrap()
}

#[test]
fn undercity_uses_visible_nodes_and_the_current_branch_and_variant() {
    let image = screenshot();
    let build = sample();
    let frame = frame(&image);
    assert!(page(&frame));
    let view = read(&frame, &build, &build.variants[0]);
    assert_eq!(view.branch.as_deref(), Some(UNDERCITY));
    assert_eq!((view.level, view.available), (Some(0), Some(0)));
    assert!(view.located && view.has_targets);
    assert_eq!(view.marks.len(), 6, "{view:?}");
    for (id, x, y) in [
        (562, 1990, 810),
        (563, 2190, 810),
        (692, 1890, 922),
        (712, 2090, 922),
        (560, 1790, 1035),
        (551, 2090, 1147),
    ] {
        let m = view.marks.iter().find(|m| m.id == id).unwrap();
        assert!(m.x.abs_diff(x) <= 3 && m.y.abs_diff(y) <= 3, "{m:?}");
        assert_eq!((m.target, m.current, m.locked), (1, None, None));
    }
    let wrong = read(&frame, &build, &build.variants[1]);
    assert!(!wrong.has_targets && wrong.marks.is_empty());
    let switched = read(&frame, &build, &build.variants[2]);
    assert_eq!(switched.marks.len(), 1);
    assert_eq!(switched.marks[0].id, 688);
}

#[test]
fn hidden_tree_wrong_tab_changed_numbers_and_missing_rims_never_reuse_marks() {
    let build = sample();
    let original = screenshot();
    let scan = |image: &RgbaImage| read(&frame(image), &build, &build.variants[0]);
    for (x, y, w, h) in [(2060, 110, 60, 70), (2030, 210, 130, 40)] {
        let mut changed = original.clone();
        imageops::replace(&mut changed, &RgbaImage::new(w, h), x, y);
        assert!(page(&frame(&changed)));
        assert_eq!(scan(&changed), WarplanView::default());
    }
    let mut multiple = original.clone();
    let tab = imageops::crop_imm(&original, 2060, 110, 60, 70).to_image();
    imageops::replace(&mut multiple, &tab, 2124, 110);
    assert_eq!(scan(&multiple), WarplanView::default());

    let mut ambiguous = original.clone();
    let diamond = imageops::crop_imm(&original, 2030, 638, 120, 120).to_image();
    imageops::replace(&mut ambiguous, &diamond, 2030, 440);
    assert!(!scan(&ambiguous).located);
    let mut changed = original.clone();
    for (x, y) in [(2431, 264), (1783, 286)] {
        imageops::replace(
            &mut changed,
            &RgbaImage::from_pixel(10, 3, image::Rgba([70, 70, 140, 255])),
            x - 5,
            y - 1,
        );
    }
    let view = scan(&changed);
    assert!(view.located);
    assert_eq!((view.level, view.available), (None, None));

    imageops::replace(&mut changed, &RgbaImage::new(100, 100), 1940, 760);
    let view = scan(&changed);
    assert_eq!(view.marks.len(), 5);
    assert!(view.marks.iter().all(|m| m.id != 562));
    imageops::replace(&mut changed, &RgbaImage::new(900, 480), 1640, 750);
    assert!(scan(&changed).marks.is_empty());
    assert_eq!(scan(&original).marks.len(), 6);
}

#[test]
fn reanchor_after_scroll_and_render_only_the_current_viewport() {
    let build = sample();
    let image = screenshot();
    let scan = |image: &RgbaImage| read(&frame(image), &build, &build.variants[0]);
    for h in [1080, 720] {
        let scaled = imageops::resize(&image, h * 16 / 9, h, imageops::FilterType::Triangle);
        let marks = scan(&scaled).marks;
        assert_eq!(marks.len(), 6, "{h} {:?}", scan(&scaled));
        let m = marks.iter().find(|m| m.id == 562).unwrap();
        assert!(m.x.abs_diff(1990 * h as i32 / 1440) <= 3 && m.y.abs_diff(810 * h as i32 / 1440) <= 3);
    }
    // Translate just the scrollable tree. There is no evidence yet for
    // the final node, even though its projected position is now on screen.
    let mut changed = image.clone();
    let tree = imageops::crop_imm(&image, 1640, 580, 860, 612).to_image();
    imageops::replace(&mut changed, &RgbaImage::new(900, 860), 1640, 340);
    imageops::replace(&mut changed, &tree, 1671, 340);
    let view = scan(&changed);
    assert_eq!(view.marks.len(), 6, "{view:?}");
    assert!(view.marks.iter().all(|m| m.id != 549));
    let moved = view.marks.iter().find(|m| m.id == 562).unwrap();
    assert!(moved.x.abs_diff(2021) <= 3 && moved.y.abs_diff(570) <= 3);
    // A synthetic newly exposed disc is now positively visible.
    let disc = imageops::crop_imm(&image, 2045, 877, 90, 90).to_image();
    imageops::replace(&mut changed, &disc, 2076, 1088);
    let new = scan(&changed).marks;
    assert_eq!(new.len(), 7);
    assert!(new.iter().any(|m| m.id == 549 && m.y.abs_diff(1133) <= 3));
    let back = scan(&image);
    assert!(back.marks.iter().all(|m| m.id != 549));
}

#[test]
fn reject_inventory_combat_and_other_activities_before_searching_the_tree() {
    let build = sample();
    for file in [
        "25cq-helm.png",
        "25cq-pants.png",
        "blacksmith-compare.jpg",
        "blacksmith-salvage.png",
        "controller-inventory.jpg",
        "controller-stash.jpg",
        "lunging-unlearned.png",
        "ring-compare-tabs.png",
        "skill-pair-full.webp",
        "skill-pair-panel.webp",
        "skill-pair-single-full.webp",
        "skill-pair-single.webp",
        "spirit-brazier.png",
        "warehouse-stash.png",
        "warehouse-town.png",
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(file);
        let mut image = image::open(path).unwrap().into_rgba8();
        for p in image.pixels_mut() {
            p.0.swap(0, 2);
        }
        let f = frame(&image);
        assert!(!page(&f), "{file}");
        assert_eq!(
            read(&f, &build, &build.variants[0]),
            WarplanView::default(),
            "{file}"
        );
    }
}

#[test]
#[ignore = "requires the 55 desktop sessions in D4_IMPORT_EXPORT"]
fn every_exported_variant_only_marks_its_visible_undercity_targets() {
    let dir = std::env::var_os("D4_IMPORT_EXPORT").unwrap();
    let image = screenshot();
    let f = frame(&image);
    let mut totals = (0, 0, 0, 0);
    // Independent annotation of the captured viewport. The lower 549 is
    // offscreen; other activities reuse these IDs with different meanings.
    let visible = [550, 560, 562, 563, 688, 690, 692, 705, 712, 551];
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let session: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let selected = session["variant"].as_u64().unwrap() as usize;
        let build: BuildData = serde_json::from_value(session["build"].clone()).unwrap();
        let view = read(&f, &build, &build.variants[selected]);
        let raw = session["build"]["variants"][selected]["source"]["warplan"][UNDERCITY].as_object();
        assert_eq!(view.branch.as_deref(), Some(UNDERCITY));
        assert_eq!(view.has_targets, raw.is_some(), "{path:?}");
        let mut expected = Vec::new();
        if let Some(targets) = raw {
            for id in visible {
                if let Some(rank) = targets.get(&id.to_string()) {
                    expected.push((id, rank.as_u64().unwrap() as u32));
                }
            }
            totals.1 += 1;
            totals.2 += targets.len();
        }
        let mut actual: Vec<_> = view.marks.iter().map(|m| (m.id, m.target)).collect();
        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(actual, expected, "{path:?}");
        totals.0 += 1;
        totals.3 += actual.len();
    }
    assert_eq!(totals, (55, 36, 219, 213));
}

#[test]
fn simulated_focus_dimming_does_not_move_marks_or_assign_player_ranks() {
    let build = sample();
    let mut image = screenshot();
    let read_current = |image: &RgbaImage| read(&frame(image), &build, &build.variants[0]);
    let before = read_current(&image);
    for (x, _, pixel) in image.enumerate_pixels_mut() {
        for v in &mut pixel.0[..3] {
            *v = if x < 940 { *v / 2 } else { v.saturating_mul(2) };
        }
    }
    assert_eq!(read_current(&image).marks, before.marks);
}

fn mouse_screen(path: impl AsRef<std::path::Path>) -> RgbaImage {
    let mut img = image::open(path).unwrap().into_rgba8();
    for p in img.pixels_mut() {
        p.0.swap(0, 2);
    }
    img
}

#[test]
#[ignore = "requires D4_WARPLAN_MOUSE and the 55 D4_IMPORT_EXPORT sessions"]
fn nine_mouse_branches_match_all_desktop_sessions() {
    let dir = std::path::PathBuf::from(std::env::var_os("D4_WARPLAN_MOUSE").unwrap());
    verify_exports(&dir, "jpg");
}

#[test]
#[ignore = "requires D4_WARPLAN_CONTROLLER tactics capture and D4_IMPORT_EXPORT"]
fn controller_tactics_uses_only_visible_variant_targets_after_pan() {
    let dir = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let session: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("25BM-2.json")).unwrap()).unwrap();
    let build: BuildData = serde_json::from_value(session["build"].clone()).unwrap();
    let original = mouse_screen(std::env::var_os("D4_WARPLAN_CONTROLLER").unwrap());
    let scan = |image: &RgbaImage, variant: usize| read(&frame(image), &build, &build.variants[variant]);
    let empty = scan(&original, 4);
    assert_eq!(empty.branch.as_deref(), Some("Warplans_General"));
    assert!(empty.omitted && !empty.has_targets && empty.marks.is_empty());
    assert!(empty.summary(&build).contains("未提供"));
    assert_eq!(scan(&original, 1).marks.len(), 4);
    let mut covered = original.clone();
    imageops::replace(&mut covered, &RgbaImage::new(100, 100), 1880, 660);
    let masked = scan(&covered, 1);
    assert_eq!(masked.marks.len(), 3);
    assert!(masked.marks.iter().all(|m| m.id != 755));
    imageops::replace(&mut covered, &RgbaImage::new(820, 810), 1720, 320);
    assert!(scan(&covered, 1).marks.is_empty());
    let tree = imageops::crop_imm(&original, 1770, 320, 753, 800).to_image();
    for (dx, dy) in [(0, 0), (-34, 80), (24, -43)] {
        let mut image = original.clone();
        imageops::replace(&mut image, &RgbaImage::new(860, 880), 0, 260);
        imageops::replace(&mut image, &RgbaImage::new(860, 800), 1700, 320);
        imageops::replace(&mut image, &tree, 1770 + dx, 320 + dy);
        let view = scan(&image, 1);
        eprintln!("pan {dx} {dy}: {view:?}");
        for (id, x, y, rank) in [
            (562, 2064, 419, 3),
            (755, 1931, 710, 3),
            (758, 2361, 918, 3),
            (771, 1960, 553, 1),
        ] {
            let mark = selected(&view, id);
            assert_eq!(mark.target, rank);
            assert!(mark.x.abs_diff(x + dx as i32) <= 4 && mark.y.abs_diff(y + dy as i32) <= 4);
        }
        assert_eq!(view.marks.len(), 4);
    }
}

#[test]
#[ignore = "requires D4_WARPLAN_MOUSE/wgc and D4_IMPORT_EXPORT"]
fn nine_translated_trees_keep_their_catalog_ids() {
    let dir = std::path::PathBuf::from(std::env::var_os("D4_WARPLAN_MOUSE").unwrap()).join("wgc");
    let exported = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let session: serde_json::Value =
        serde_json::from_slice(&std::fs::read(exported.join("25BM-2.json")).unwrap()).unwrap();
    let build: BuildData = serde_json::from_value(session["build"].clone()).unwrap();
    let mut failures = Vec::new();
    // Simulate focus on the right tab, leaving real captions and rims intact.
    let header = RgbaImage::from_pixel(90, 36, image::Rgba([24, 24, 140, 255]));
    for (i, file) in [
        "tactics",
        "whispers",
        "nightmare",
        "helltide",
        "undercity",
        "boss",
        "hordes",
        "pit",
        "season",
    ]
    .iter()
    .enumerate()
    {
        let original = mouse_screen(dir.join(format!("{file}.png")));
        let branch = build.warplan_branch(TABS[i].0).unwrap();
        let scaled = imageops::resize(&original, 2402, 1351, imageops::FilterType::Triangle);
        let panel = Panel::new(&frame(&scaled)).unwrap();
        assert_eq!(Mouse(&panel).branch(), Some(branch.key.as_str()), "{file}");
        let source = Panel::new(&frame(&original)).unwrap();
        let mouse = Mouse(&source);
        let tree = imageops::crop_imm(&original, 1650, 360, 875, 835).to_image();
        for (dx, dy) in [(16, -10), (-17, 13)] {
            let mut shifted = original.clone();
            imageops::replace(&mut shifted, &header, 1330, 14);
            imageops::replace(&mut shifted, &tree, 1650 + dx, 360 + dy);
            let panel = Panel::new(&frame(&shifted)).unwrap();
            let hits = Mouse(&panel).panned_nodes(branch).unwrap_or_default();
            let variant = build
                .variants
                .iter()
                .find(|v| v.warplan_targets(branch).is_some())
                .unwrap();
            let start = std::time::Instant::now();
            let view = read(&frame(&shifted), &build, variant);
            let elapsed = start.elapsed();
            let targets = variant.warplan_targets(branch).unwrap();
            for &(id, x, y) in &hits {
                if let Some(rank) = targets.get(&id) {
                    let mark = selected(&view, id);
                    assert_eq!((mark.x, mark.y, mark.target), (x, y, *rank));
                }
            }
            assert!(!view.marks.is_empty());
            // Confirmed badges and lit paths move with the tree.
            for m in &view.marks {
                if let Some(value) = m.current {
                    let n = branch.nodes.iter().find(|n| n.id == m.id).unwrap();
                    assert!(value <= n.ranks.unwrap());
                    let rim = mouse.rim(n).unwrap();
                    if n.ranks == Some(1) {
                        assert_eq!(value, 1);
                        assert!(mouse.active_path(branch, m.id, rim));
                    } else {
                        assert_eq!(mouse.rank(rim, n.ranks.unwrap(), n.kind == "choice"), Some(value));
                    }
                }
            }
            assert_eq!(view.branch.as_deref(), Some(branch.key.as_str()));
            assert!(view.has_targets && view.located, "{file} {dx} {view:?}");
            eprintln!("{file} {dx} {} hits {:?}", hits.len(), elapsed);
            for n in &branch.nodes {
                if !matches!(n.kind.as_str(), "passive" | "choice") {
                    continue;
                }
                let Some(r) = mouse.rim(n) else { continue };
                let (x, y) = mouse.pos(r.x, r.y);
                let (x, y) = (x + dx as i32, y + dy as i32);
                if !(1708..=2521).contains(&x) || !(377..=1156).contains(&y) {
                    continue;
                }
                if !hits
                    .iter()
                    .any(|&(id, u, v)| id == n.id && u.abs_diff(x) <= 4 && v.abs_diff(y) <= 4)
                {
                    failures.push((file, dx, n.id, x, y));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

fn verify_exports(dir: &std::path::Path, ext: &str) {
    let captures: Vec<_> = [
        "tactics",
        "whispers",
        "nightmare",
        "helltide",
        "undercity",
        "boss",
        "hordes",
        "pit",
        "season",
    ]
    .map(|file| mouse_screen(dir.join(format!("{file}.{ext}"))))
    .into();
    let mut totals = (0, 0, 0, 0);
    for entry in std::fs::read_dir(std::env::var_os("D4_IMPORT_EXPORT").unwrap()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let session: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let build: BuildData = serde_json::from_value(session["build"].clone()).unwrap();
        let idx = session["variant"].as_u64().unwrap() as usize;
        let raw = &session["build"]["variants"][idx]["source"]["warplan"];
        for (slot, image) in captures.iter().enumerate() {
            let f = frame(image);
            let view = read(&f, &build, &build.variants[idx]);
            let key = TABS[slot].0;
            assert_eq!(view.branch.as_deref(), Some(key), "{path:?}");
            assert_eq!(view.level, Some([3, 1, 1, 3, 2, 0, 1, 0, 10][slot]));
            assert_eq!(view.available, Some(0));
            let Some(nodes) = raw.get(key).and_then(|v| v.as_object()) else {
                assert!(!view.has_targets && view.marks.is_empty());
                continue;
            };
            assert_eq!(view.marks.len(), nodes.len(), "{path:?} {key} {nodes:?} {view:?}");
            for mark in view.marks {
                assert_eq!(nodes[&mark.id.to_string()], mark.target);
                totals.2 += 1;
                totals.3 += mark.target;
            }
            totals.1 += 1;
        }
        totals.0 += 1;
    }
    assert_eq!(totals, (55, 295, 2107, 3829));
}

fn shot(file: &str) -> RgbaImage {
    mouse_screen(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures/warplan")
            .join(format!("{file}.png")),
    )
}

fn selected(view: &WarplanView, id: u32) -> &WarplanMark {
    view.marks
        .iter()
        .find(|m| m.id == id)
        .unwrap_or_else(|| panic!("missing {id}: {view:?}"))
}

#[test]
#[ignore = "offline war plan frames and a matching imported catalog"]
fn external_activity_frames() {
    let cases: Vec<(u32, std::path::PathBuf)> = serde_json::from_slice(
        &std::fs::read(std::env::var_os("D4_SCENE_REPLAY").unwrap()).unwrap(),
    ).unwrap();
    let exported = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let session: serde_json::Value = serde_json::from_slice(
        &std::fs::read(exported.join("25BM-2.json")).unwrap(),
    ).unwrap();
    let build: BuildData = serde_json::from_value(session["build"].clone()).unwrap();
    assert!(!cases.is_empty());
    let mut misses = Vec::new();
    for (id, path) in cases {
        let mut img = image::load_from_memory(&std::fs::read(path).unwrap()).unwrap().into_rgba8();
        for p in img.pixels_mut() { p.0.swap(0, 2); }
        let f = frame(&img);
        let p = Panel::new(&f).unwrap();
        let m = Mouse(&p);
        let key = m.branch();
        let start = std::time::Instant::now();
        let view = read(&f, &build, &build.variants[1]);
        let elapsed = start.elapsed().as_micros();
        let marks: Vec<_> = view.marks.iter().map(|v| (v.id, v.x, v.y, v.current)).collect();
        println!("PLAN {}", serde_json::json!({"id":id,"side":p.sidebar,"page":p.page(),"key":key,
            "located":view.located,"guide":view.has_targets,"marks":marks,"us":elapsed}));
        if !p.page() || key.is_none() { misses.push(id); }
        if view.located {
            let branch = build.warplan_branch(key.unwrap()).unwrap();
            let targets = build.variants[1].warplan_targets(branch).unwrap();
            let mut offsets = Vec::new();
            for mark in &view.marks {
                assert_eq!(targets.get(&mark.id), Some(&mark.target));
                let node = branch.nodes.iter().find(|n| n.id == mark.id).unwrap();
                let (u, v) = Mouse::center(node).unwrap();
                let (x, y) = m.pos(u, v);
                offsets.push((mark.x - x, mark.y - y));
            }
            let tolerance = 2 * p.px(3).max(2);
            for &(a, b) in &offsets {
                assert!(offsets.iter().all(|&(x, y)| (a-x).abs().max((b-y).abs()) <= tolerance), "inconsistent fit on {id}");
            }
        }
    }
    assert!(misses.is_empty(), "unconfirmed pages: {misses:?}");
}

fn mouse_sample(
    key: &str,
    nodes: &[(u32, &str, f32, f32, u32)],
    edges: &[[u32; 2]],
    picks: serde_json::Value,
) -> BuildData {
    let nodes: Vec<_> = nodes
        .iter()
        .map(|(id, kind, x, y, ranks)| {
            serde_json::json!({
                "id":id,"type":kind,"x":x,"y":y,"name":"节点","ranks":ranks
            })
        })
        .collect();
    let mut build = sample();
    build.warplan_catalog.push(
        serde_json::from_value(serde_json::json!({
            "key":key,"name":"分支","icon":1,"rootIcon":2,"maxPoints":10,
            "rulesVersion":2,"nodes":nodes,"edges":edges
        }))
        .unwrap(),
    );
    build.variants[0]
        .source
        .as_mut()
        .unwrap()
        .fields
        .get_mut("warplan")
        .unwrap()[key] = picks;
    build
}

fn tactics_sample() -> BuildData {
    // 25BM/2 and the supporting neighbors of its four General targets.
    mouse_sample(
        "Warplans_General",
        &[
            (565, "root", 11.4, 43.24, 0),
            (764, "joint", 12.53, 975.35, 0),
            (766, "joint", 14.01, -640.85, 0),
            (562, "passive", -1778.02, -640.85, 3),
            (751, "passive", 2665.53, -1219.34, 3),
            (755, "passive", -2910.13, 681.20, 3),
            (758, "passive", 768.91, 1623.62, 3),
            (771, "passive", -2666.46, -29.387, 1),
        ],
        &[
            [565, 764],
            [565, 766],
            [562, 766],
            [771, 562],
            [766, 751],
            [755, 764],
            [764, 758],
        ],
        serde_json::json!({"562":3,"755":3,"758":3,"771":1}),
    )
}

#[test]
fn standalone_activity_needs_selected_tab_and_matching_branch() {
    let mut im=shot("tactics");
    let right=imageops::crop_imm(&im,1300,0,743,1152).to_image();
    imageops::replace(&mut im,&RgbaImage::new(2048,1152),0,0);
    imageops::replace(&mut im,&right,1305,0);
    assert!(!page(&frame(&im)));
    imageops::replace(&mut im,&RgbaImage::from_pixel(42,43,image::Rgba([5,5,135,255])),1991,10);
    assert!(page(&frame(&im)));
    let build=tactics_sample();
    let v=read(&frame(&im),&build,&build.variants[0]);
    assert_eq!(v.branch.as_deref(),Some("Warplans_General"));
    assert_eq!(v.marks.len(),4);
    imageops::replace(&mut im,&RgbaImage::new(150,32),1624,168);
    assert!(!page(&frame(&im)));
}

#[test]
fn controller_tab_does_not_depend_on_the_left_route() {
    let build = tactics_sample();
    let mut img = shot("tactics");
    let header = imageops::resize(
        &imageops::crop_imm(&screenshot(), 0, 0, 2560, 65).to_image(),
        2048,
        52,
        imageops::FilterType::Triangle,
    );
    imageops::replace(&mut img, &header, 0, 0);
    imageops::replace(&mut img, &RgbaImage::new(690, 820), 0, 210);
    let tree = imageops::crop_imm(&img, 1320, 288, 710, 670).to_image();
    imageops::replace(&mut img, &tree, 1338, 300);
    let v = read(&frame(&img), &build, &build.variants[0]);
    assert_eq!(v.branch.as_deref(), Some("Warplans_General"));
    assert_eq!(v.marks.len(), 4, "{v:?}");
    let m = selected(&v, 562);
    assert!(m.x.abs_diff(1512) <= 3 && m.y.abs_diff(450) <= 3);
    assert_eq!(m.current, Some(1));
    // A controller layout moves the badge along with its node. Keep the
    // rest of the tree but revoke the count when the numerator is hidden.
    imageops::replace(&mut img, &RgbaImage::new(12, 8), 1516, 479);
    let covered = read(&frame(&img), &build, &build.variants[0]);
    assert_eq!(covered.marks.len(), 4);
    assert_eq!(selected(&covered, 562).current, None);
    imageops::replace(&mut img, &RgbaImage::new(710, 700), 1320, 285);
    assert!(read(&frame(&img), &build, &build.variants[0]).marks.is_empty());
}

#[test]
fn tactics_badges_and_refund_evidence_follow_the_visible_node() {
    let build = tactics_sample();
    let scan = |image: &RgbaImage| read(&frame(image), &build, &build.variants[0]);
    for file in ["tactics", "tactics-755", "tactics-771"] {
        let img = shot(file);
        let v = scan(&img);
        assert!(v.located && v.marks.len() == 4, "{file} {v:?}");
        assert_eq!((v.level, v.available), (Some(3), Some(0)));
        let partial = selected(&v, 562);
        assert_eq!((partial.current, partial.target), (Some(1), 3));
        assert!(partial.x.abs_diff(1494) <= 3 && partial.y.abs_diff(438) <= 3);
        assert_eq!(selected(&v, 771).current, Some(1));
        assert_eq!(selected(&v, 755).current, (file == "tactics-755").then_some(0));
        assert_eq!(selected(&v, 758).current, None);
    }
    let mut img = shot("tactics");
    // The slash and denominator still match when only the top half of 1 is hidden.
    imageops::replace(&mut img, &RgbaImage::new(12, 8), 1498, 467);
    assert_eq!(selected(&scan(&img), 562).current, None);
    imageops::replace(&mut img, &RgbaImage::new(34, 18), 1498, 467);
    assert_eq!(selected(&scan(&img), 562).current, None);
    imageops::replace(&mut img, &RgbaImage::new(64, 64), 1414, 470);
    assert_eq!(selected(&scan(&img), 771).current, None);
    let wrong = shot("undercity");
    imageops::replace(
        &mut img,
        &imageops::crop_imm(&wrong, 1620, 164, 156, 34).to_image(),
        1620,
        164,
    );
    assert!(scan(&img).marks.is_empty());
}

#[test]
fn mouse_undercity_hides_covered_targets_and_revokes_tooltip_only_evidence() {
    let build = sample();
    for name in ["undercity", "undercity-tip", "undercity"] {
        let view = read(&frame(&shot(name)), &build, &build.variants[0]);
        let hover = name.ends_with("-tip");
        assert_eq!(view.branch.as_deref(), Some(UNDERCITY));
        assert_eq!((view.level, view.available), (Some(2), Some(0)));
        assert_eq!(view.marks.len(), if hover { 5 } else { 7 }, "{view:?}");
        assert_eq!(selected(&view, 549).current, hover.then_some(0));
        assert_eq!(selected(&view, 549).locked, None);
        assert_eq!(selected(&view, 563).current, Some(1));
        assert!(view.marks.iter().all(|m| !hover || !matches!(m.id, 560 | 692)));
    }
}

#[test]
fn a_choice_lock_needs_the_hover_and_the_explicit_cannot_learn_text() {
    let build = mouse_sample(
        "Warplans_Whispers",
        &[
            (565, "root", 0., -1200., 0),
            (549, "choice", -650., -480., 1),
            (712, "choice", 650., -480., 1),
            (562, "passive", 1600., -920., 1),
            (563, "passive", -1600., -920., 1),
        ],
        &[[549, 565], [565, 712], [565, 562], [563, 565]],
        serde_json::json!({"712":1}),
    );
    let mut img = shot("whispers-choice");
    let scan = |image: &RgbaImage| read(&frame(image), &build, &build.variants[0]);
    let view = scan(&img);
    assert_eq!(view.branch.as_deref(), Some("Warplans_Whispers"));
    assert_eq!(selected(&view, 712).locked, Some(true));
    assert_eq!(selected(&view, 712).current, None);
    imageops::replace(&mut img, &RgbaImage::new(94, 26), 1548, 794);
    assert_eq!(selected(&scan(&img), 712).locked, None);
}

#[test]
#[ignore = "requires WGC captures in D4_WARPLAN_MOUSE/wgc and D4_IMPORT_EXPORT"]
fn native_frames_confirm_all_nine_branches_ranks_tooltips_and_locks() {
    let dir = std::path::PathBuf::from(std::env::var_os("D4_WARPLAN_MOUSE").unwrap()).join("wgc");
    verify_exports(&dir, "png");
    let exported = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let session: serde_json::Value =
        serde_json::from_slice(&std::fs::read(exported.join("25BM-2.json")).unwrap()).unwrap();
    let build: BuildData = serde_json::from_value(session["build"].clone()).unwrap();
    let scan = |file: &str, index: usize| {
        read(
            &frame(&mouse_screen(dir.join(format!("{file}.png")))),
            &build,
            &build.variants[index],
        )
    };
    assert_eq!(selected(&scan("tactics", 1), 562).current, Some(1));
    assert_eq!(selected(&scan("tactics-755b", 1), 755).current, Some(0));
    assert_eq!(selected(&scan("tactics-771b", 1), 771).current, Some(1));
    assert_eq!(selected(&scan("whispers-choice", 1), 712).locked, Some(true));
    let under = scan("undercity-tip", 4);
    assert_eq!(under.marks.len(), 5);
    assert_eq!(selected(&under, 549).current, Some(0));
}

#[test]
#[ignore = "requires seasonal mouse and WGC captures and an exported catalog"]
fn visible_ranks_need_a_legible_numerator_and_cannot_read_a_two_digit_suffix() {
    let dir = std::path::PathBuf::from(std::env::var_os("D4_WARPLAN_MOUSE").unwrap());
    let exported = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let session: serde_json::Value =
        serde_json::from_slice(&std::fs::read(exported.join("25BM-2.json")).unwrap()).unwrap();
    let build: BuildData = serde_json::from_value(session["build"].clone()).unwrap();
    // Probe all catalog nodes, even those not requested by the selected author.
    let scan = |image: &RgbaImage| {
        let panel = Panel::new(&frame(image)).unwrap();
        let mouse = Mouse(&panel);
        let branch = build.warplan_branch(mouse.branch().unwrap()).unwrap();
        let targets = branch
            .nodes
            .iter()
            .filter_map(|n| n.ranks.map(|r| (n.id, r)))
            .collect();
        let mut view = WarplanView::default();
        mouse.locate(branch, &targets, &mut view);
        view
    };
    for file in ["season.jpg", "wgc/season.png"] {
        let view = scan(&mouse_screen(dir.join(file)));
        assert_eq!(view.marks.len(), 28);
        for id in [770, 818, 826, 827, 834, 837] {
            assert_eq!(selected(&view, id).current, Some(1), "{file} {id}");
        }
        for id in [815, 816, 817, 835] {
            assert_eq!(selected(&view, id).current, None, "{file} {id}");
        }
    }
    for file in ["tactics.jpg", "wgc/tactics.png"] {
        let view = scan(&mouse_screen(dir.join(file)));
        assert_eq!(selected(&view, 751).current, Some(1));
    }
    let mut native = mouse_screen(dir.join("wgc/season.png"));
    // Keep the lit upper-right rim, but remove the link down to its neighbor.
    let mut broken = native.clone();
    imageops::replace(&mut broken, &RgbaImage::new(20, 18), 2458, 464);
    assert_eq!(selected(&scan(&broken), 826).current, None);
    // Keep the entire denominator and the lower stem of the numerator.
    let mut obscured = native.clone();
    imageops::replace(&mut obscured, &RgbaImage::new(13, 16), 2320, 573);
    assert_eq!(selected(&scan(&obscured), 818).current, None);
    // A second '1' to the left must not be silently ignored.
    let one = imageops::crop_imm(&native, 2320, 573, 13, 24).to_image();
    imageops::replace(&mut native, &one, 2307, 573);
    assert_eq!(selected(&scan(&native), 818).current, None);
}
