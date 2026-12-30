use super::*;

#[test]
fn an_unobserved_gate_is_not_an_inactive_gate() {
    assert_eq!(Gate::Unknown.active(), None);
    assert_eq!(Gate::Empty.active(), None);
    assert_eq!(Gate::Inactive.active(), Some(false));
    assert_eq!(Gate::Active.active(), Some(true));
}

#[test]
fn eternal_zoom_shows_a_planner_glyph_only_after_class_confirmation() {
    let selection: crate::desktop_session::Selection =
        serde_json::from_str(include_str!("../../../../test/fixtures/paragon/25bm-v5.json")).unwrap();
    let build = &selection.build;
    let variant = &build.variants[selection.variant];
    let mut pixels = image::open("../../test/fixtures/paragon/eternal-zoom.png").unwrap().into_rgba8();
    assert_eq!(pixels.dimensions(), (2560, 1440));
    for pixel in pixels.pixels_mut() { pixel.0.swap(0, 2); }
    let f = Frame { pixels: pixels.as_raw(), width: 2560, height: 1440 };
    let class = crate::ClassFrame::new(f.pixels, f.width, f.height).unwrap();
    let crate::scene::Scene::Paragon(field) = crate::scene::classify(&f, class) else {
        panic!("expected the Eternal side panel");
    };
    let mut guide = ParagonGuide::new(std::path::Path::new("../../data"));
    let mut solve = |confirmed| guide.update(&f, field, build, variant, confirmed, (2094.,636.), false);
    let waiting = solve(false);
    assert!(waiting.needs_class_confirmation && waiting.marks.is_empty());
    let view = solve(true);
    assert!(!view.needs_class_confirmation);
    let shown: Vec<_> = view.visible_marks(2560, 1440).collect();
    let glyphs: Vec<_> = shown.iter().filter(|(m, _)| m.kind == MarkKind::Glyph).collect();
    assert_eq!(glyphs.len(), 1);
    let (glyph, (x, y)) = glyphs[0];
    assert_eq!(glyph.label.as_deref(), Some("利用"));
    assert!((x - 2276.).hypot(y - 434.) <= 3., "glyph ({x}, {y})");
    println!("visible={} glyph=({x},{y})", shown.len());
    assert!(solve(false).marks.is_empty());
}

#[test]
fn isolated_board_replay_only_marks_visible_nodes_after_confirmation() {
    let selection: crate::desktop_session::Selection =
        serde_json::from_str(include_str!("../../../../test/fixtures/paragon/25bm-v5.json")).unwrap();
    let mut build = selection.build;
    let variant = &mut build.variants[selection.variant];
    variant.paragon.retain(|b| b.glyphs.iter().any(|g| g.name == "利用"));
    assert_eq!(variant.paragon.len(), 1);
    variant.paragon[0].connection = None;
    variant.paragon_partial = true;
    variant.paragon_topology_complete = false;
    let build = Arc::new(build);
    let mut pixels = image::open("../../test/fixtures/paragon/eternal-zoom.png").unwrap().into_rgba8();
    for pixel in pixels.pixels_mut() { pixel.0.swap(0, 2); }
    let frame = Frame { pixels: pixels.as_raw(), width: 2560, height: 1440 };
    let class = crate::ClassFrame::new(frame.pixels, frame.width, frame.height).unwrap();
    let crate::scene::Scene::Paragon(field) = crate::scene::classify(&frame, class) else { panic!() };
    let mut guide = ParagonGuide::new(std::path::Path::new("../../data"));
    guide.enable_background(build.clone(), selection.variant).unwrap();
    let mut solve = |confirmed| {
        guide.poll_background();
        guide.update(&frame, field, &build, &build.variants[selection.variant], confirmed, (2094.,636.), false)
    };
    assert!(solve(false).marks.is_empty());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let view = solve(true);
        assert!(view.portals.is_empty() && view.marks.iter().all(|m| m.kind != MarkKind::Gate));
        if view.visible_marks(2560,1440).any(|(m,(x,y))|
            m.label.as_deref()==Some("利用") && (x-2276.).hypot(y-434.)<=3.) { break; }
        assert!(Instant::now() < deadline, "isolated glyph was not recognized");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(solve(false).marks.is_empty());
}

#[test]
fn wrong_attached_board_only_suppresses_its_own_marks() {
    let selected: crate::desktop_session::Selection =
        serde_json::from_str(include_str!("../../../../test/fixtures/paragon/25bm-v5.json")).unwrap();
    let build = &selected.build;
    let mut variant = build.variants[selected.variant].clone();
    let child = variant.paragon.iter_mut().find(|b| b.id=="Paragon_Barb_03").unwrap();
    child.id = "Paragon_Barb_01".into();
    child.selected.clear();
    child.glyphs.clear();
    let mut pixels = image::open("../../test/fixtures/paragon/root.jpg").unwrap().into_rgba8();
    for p in pixels.pixels_mut() { p.0.swap(0,2); }
    let frame = Frame { pixels: pixels.as_raw(), width:2048, height:1152 };
    let Some(CharacterTab::Paragon(field)) = frame.character_tab() else {panic!()};
    let view = ParagonTracking::default().view(&frame,field,build,&variant,true,((0.,0.),false));
    assert_eq!(view.instruction.as_deref(),Some("攻略要求：出血"));
    assert_eq!(view.boards, ["开始", "血怒"]);
    assert_eq!(view.visible_marks(2048,1152).count(),96);
}

#[test]
fn guide_marks_stay_on_selected_cells_across_gate_states() {
    use ConnectionState::*;
    let mut cells = vec![1; SIDE * SIDE];
    cells[10 * SIDE] = GATE;
    cells[7 * SIDE + 9] = SOCKET;
    let build: BuildData = serde_json::from_value(serde_json::json!({
        "bd": "test", "title": "test",
        "paragonBoards": {"root": {"name": "Root", "cells": cells}, "next": {"name": "Next", "cells": []}},
        "variants": [{"name": "test", "totalPoints": 0, "nodes": [], "paragon": [
            {"id": "root", "rotation": 1, "selected": [[10,0], [7,9], [16,13]],
             "glyphs": [{"cell": [7,9], "name": "Glyph", "rank": 15}]},
            {"id": "next", "rotation": 0, "selected": [], "glyphs": []}
        ]}]
    })).unwrap();
    let boards = &build.variants[0].paragon;
    let plans = [
        PlannedBoard { board: &boards[0], position: [0,0], neighbors: [Some(1), None, None, None] },
        PlannedBoard { board: &boards[1], position: [0,-1], neighbors: [None, None, Some(0), None] },
    ];
    let model = Rotated::new("root", &build.paragon_boards["root"], 1);
    let m = Match { x: 0, y: 0, board: &model, score: 1.0 };
    let alignment = Alignment { x: 32.0, y: 32.0, step_x: 32.0, step_y: 32.0 };
    let width = (SIDE + 1) * 32;
    let field = Field { clip: RectI { x: 0, y: 0, w: width as i32, h: width as i32 }, full: false };
    // Include an unselected node with a visible rim at (10, 1), next to the gate.
    let mut pixels = vec![0; width * width * 4];
    for (c, r, gate) in [(10, 0, true), (13, 9, false), (4, 13, false), (10, 1, false)] {
        let (cx, cy) = alignment.point(c, r);
        for dy in -16i32..=16 {
            for dx in -16i32..=16 {
                let radius = if gate { (dx.abs() + dy.abs()) as f32 } else { (dx as f32).hypot(dy as f32) };
                if (radius - 12.0).abs() < 1.1 {
                    let pos = ((cy as i32 + dy) as usize * width + (cx as i32 + dx) as usize) * 4;
                    pixels[pos..pos + 3].fill(255);
                }
            }
        }
    }
    let frame = Frame { pixels: &pixels, width, height: width };
    for state in [Unknown, Empty, Pending(false), Pending(true), Aligned, Linked] {
        let mut view = ParagonView {
            clip: field.clip,
            instruction: Some("等待确认接门".into()),
            ..ParagonView::default()
        };
        draw_board(&frame, field, &build, &plans, &plans[0], &m, &alignment,
            &[state, Empty, Empty, Empty], &mut view);
        let marks: Vec<_> = view.marks.iter().map(|m| (m.x, m.y, m.kind)).collect();
        assert_eq!(marks, [(352.5, 32.5, MarkKind::Gate), (448.5, 320.5, MarkKind::Glyph),
                           (160.5, 448.5, MarkKind::Node)]);
        assert_eq!(view.marks[1].label.as_deref(), Some("Glyph"));
        assert_eq!(view.portals.len(), usize::from(matches!(state, Pending(_))));
        assert_eq!(view.instruction.as_deref(), Some("等待确认接门"));
        assert_eq!(view.marks[0].label.as_deref(), match state {
            Pending(false) => Some("待解锁·Next"),
            Pending(true) => Some("可接入·Next"),
            _ => None,
        });
        // The tooltip touches only the caption, not the gate diamond.
        let card = RectI { x: 400, y: 55, w: 60, h: 40 };
        view.hover_rect = Some(card);
        let gate_visible = view.visible_marks(width as i32, width as i32)
            .any(|(m, _)| m.kind == MarkKind::Gate);
        assert!(gate_visible);
        // Captions may move to another side, but must never overlap the
        // hover card that covers the original slot.
        for (_, r) in view.captions(width as i32, width as i32).placed {
            let overlap = r.x < card.x + card.w && r.x + r.w > card.x
                && r.y < card.y + card.h && r.y + r.h > card.y;
            assert!(!overlap, "caption {r:?} overlaps hover card {card:?}");
        }
        view.hover_rect = Some(RectI { x: 343, y: 32, w: 60, h: 40 });
        assert!(!view.visible_marks(width as i32, width as i32)
            .any(|(m, _)| m.kind == MarkKind::Gate));
    }
}

#[test]
fn gate_actions_require_a_visible_rim_and_current_evidence_on_both_sides() {
    let mut cells = vec![0; SIDE * SIDE];
    cells[10] = GATE;
    cells[10 * SIDE + 10] = START;
    let build: BuildData = serde_json::from_value(serde_json::json!({
        "bd":"test", "title":"test",
        "paragonBoards":{"root":{"name":"起始盘","cells":cells}, "next":{"name":"下盘","cells":cells}},
        "variants":[{"name":"test","totalPoints":0,"nodes":[],"paragonTopologyComplete":true,
            "paragon":[{"id":"root","rotation":0,"selected":[[0,10]],"glyphs":[]},
                       {"id":"next","rotation":2,"selected":[],"glyphs":[],
                        "connection":{"parent":"root","direction":[0,-1]}}]}]
    })).unwrap();
    let models = models_for(&build);
    let plans = planned_boards(&build.variants[0], &models).unwrap();
    let root = models.iter().find(|m| m.id == "root" && m.rotation == 0).unwrap();
    let matches = [Match { board: root, x: 0, y: 0, score: 1.0 }];
    let alignment = Alignment { x: -256., y: 64., step_x: 32., step_y: 32. };
    let mut tracking = ParagonTracking::default();
    let mut render = |pixels: &[u8], top| {
        let frame = Frame { pixels, width: 128, height: 128 };
        let field = Field { clip: RectI { x: 0, y: top, w: 128, h: 128 - top }, full: false };
        let mut view = ParagonView { clip: field.clip, ..ParagonView::default() };
        tracking.draw(&frame, field, &build, &plans, &models, &alignment, &matches, &mut view);
        view
    };
    for (rim, expected) in [([255,255,255], "待解锁·下盘"), ([0,0,255], "可接入·下盘")] {
        let mut pixels = vec![0u8; 128 * 128 * 4];
        for y in 61..=67 {
            for x in 61..=67 {
                let i = (y * 128 + x) * 4;
                pixels[i..i + 3].fill(255);
            }
        }
        let absent = render(&pixels, 0);
        assert!(absent.marks.is_empty() && absent.portals.is_empty() && absent.instruction.is_none());
        for y in 50usize..=78 {
            for x in 50usize..=78 {
                if (11..=13).contains(&(x.abs_diff(64) + y.abs_diff(64))) {
                    let i = (y * 128 + x) * 4;
                    pixels[i..i + 3].copy_from_slice(&rim);
                }
            }
        }
        let clear = render(&pixels, 0);
        assert_eq!(clear.marks.len(), 1);
        assert_eq!(clear.marks[0].label.as_deref(), Some(expected));
        assert_eq!(clear.portals.len(), 1);
        assert!(clear.instruction.is_none());
        // The gate is still in view. Its facing cell is now outside the
        // clip, so cached Pending must not imply either actionable state.
        let clipped = render(&pixels, 40);
        assert_eq!(clipped.marks.len(), 1);
        assert!(clipped.marks[0].label.is_none() && clipped.portals.is_empty());
        assert!(clipped.instruction.is_none());
        assert!(render(&pixels, 0) == clear);
    }
}

#[test]
fn locked_node_pixels_track_a_round_trip_without_drift() {
    let width = 320usize;
    let height = 240usize;
    let field = Field {
        clip: RectI {
            x: 0,
            y: 0,
            w: 320,
            h: 240,
        },
        full: false,
    };
    let a = Alignment {
        x: 9.0,
        y: 11.0,
        step_x: 18.0,
        step_y: 18.0,
    };
    let mut state = 17u32;
    let original: Vec<_> = (0..width * height)
        .flat_map(|_| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            [((state >> 24) as u8).max(40); 4]
        })
        .collect();
    let frame = Frame {
        pixels: &original,
        width,
        height,
    };
    let mut reference = NodeReference::at(&frame, field, &a);
    let mut shifted = vec![0; original.len()];
    for y in 8..height {
        let src = y * width * 4;
        let dest = ((y - 8) * width + 4) * 4;
        shifted[dest..dest + (width - 4) * 4]
            .copy_from_slice(&original[src..src + (width - 4) * 4]);
    }
    let moved = Frame {
        pixels: &shifted,
        width,
        height,
    };
    assert!(!reference.agrees(&moved));
    assert_eq!(reference.follow_pan(&moved, (0.0, 0.0)), Some((4, -8)));
    assert!(reference.agrees(&moved));
    assert_eq!(reference.follow_pan(&frame, (0.0, 0.0)), Some((-4, 8)));
    assert!(reference.agrees(&frame));
    let blank = vec![0; original.len()];
    assert_eq!(
        reference.follow_pan(
            &Frame {
                pixels: &blank,
                width,
                height
            },
            (4.0, -8.0)
        ),
        None
    );
    assert_eq!(reference.offset, (0, 0));
}

#[test]
fn shifted_marks_respect_the_tooltip_and_panel_clip() {
    let mut view = ParagonView {
        clip: RectI { x: 10, y: 10, w: 300, h: 200 },
        hover_rect: Some(RectI { x: 160, y: 80, w: 50, h: 50 }),
        ..ParagonView::default()
    };
    let mark = Mark { x: 100.0, y: 100.0, pitch: 30.0, kind: MarkKind::Node, label: None, active: Some(false), socket: None, glyph_matched: false };
    assert_eq!(view.screen_position(&mark, 800, 600), Some((100.0, 100.0)));
    view.display_offset = (52.0, 0.0);
    assert_eq!(view.screen_position(&mark, 800, 600), None);
    view.display_offset = (-91.0, 0.0);
    assert_eq!(view.screen_position(&mark, 800, 600), None);
}

#[test]
fn confirmed_drag_follows_a_reversal_between_captures() {
    let base = Alignment {
        x: 100.0,
        y: 80.0,
        step_x: 100.0,
        step_y: 100.0,
    };
    let field = Field {
        clip: RectI {
            x: 0,
            y: 0,
            w: 800,
            h: 600,
        },
        full: false,
    };
    let now = Instant::now();
    let step = |ms| now + Duration::from_millis(ms);
    let mut drag = DragDisplay::new(&base, field, (0.0, 0.0), now);
    drag.correction(&base, (0.0, 0.0), now).unwrap();
    let moved = Alignment { x: 120.0, ..base };
    let outward = drag.correction(&moved, (40.0, 0.0), step(30)).unwrap();
    let inward = drag.correction(&moved, (5.0, 0.0), step(50)).unwrap();
    assert!(outward.0 > 0.0 && inward.0 < 0.0);
    assert_eq!(outward.1, inward.1);

    // At the same instant, the composited layer still corresponds to the
    // corner in the input history. It follows the return leg on a later tick.
    drag.composited = true;
    let corner = drag.correction(&moved, (5.0, 0.0), step(50)).unwrap();
    let returning = drag.correction(&moved, (0.0, 0.0), step(70)).unwrap();
    assert!(corner.0 > 0.0 && returning.0 < 0.0);
}

#[test]
fn blank_tile_preview_expires_without_camera_motion() {
    let base = Alignment {
        x: 100.0,
        y: 80.0,
        step_x: 100.0,
        step_y: 100.0,
    };
    let field = Field {
        clip: RectI {
            x: 0,
            y: 0,
            w: 800,
            h: 600,
        },
        full: false,
    };
    let now = Instant::now();
    let mut drag = DragDisplay::new(&base, field, (0.0, 0.0), now);
    drag.blank_press = true;
    let step = |ms| now + Duration::from_millis(ms);
    assert_eq!(drag.correction(&base, (0.0, 0.0), now), Some((0.0, 0.0)));
    drag.correction(&base, (24.0, 0.0), step(18)).unwrap();
    let (dx, dy) = drag.correction(&base, (50.0, 0.0), step(40)).unwrap();
    assert!(dx > 0.0 && dx <= 40.0 && dy == 0.0);
    assert_eq!(
        drag.correction(&base, (50.0, 0.0), step(89)),
        Some((0.0, 0.0))
    );
    assert!(!drag.confirmed);
}

#[test]
fn drag_display_requires_visible_motion_and_resets_on_zoom() {
    let base = Alignment {
        x: 100.0,
        y: 80.0,
        step_x: 100.0,
        step_y: 100.0,
    };
    let field = Field {
        clip: RectI {
            x: 0,
            y: 0,
            w: 800,
            h: 600,
        },
        full: false,
    };
    let now = Instant::now();
    let mut drag = DragDisplay::new(&base, field, (0.0, 0.0), now);
    let step = |ms| now + Duration::from_millis(ms);
    assert_eq!(drag.correction(&base, (0.0, 0.0), now), Some((0.0, 0.0)));
    assert_eq!(
        drag.correction(&base, (20.0, 0.0), step(16)),
        Some((0.0, 0.0))
    );
    let moved = Alignment { x: 118.0, ..base };
    let (dx, dy) = drag.correction(&moved, (35.0, 0.0), step(32)).unwrap();
    assert!(dx > 0.0 && dx < base.step_x && dy == 0.0);
    assert_eq!(
        drag.correction(&moved, (35.0, 0.0), step(108)),
        Some((0.0, 0.0))
    );
    let zoom = Alignment {
        step_x: 120.0,
        step_y: 120.0,
        ..moved
    };
    assert_eq!(drag.correction(&zoom, (35.0, 0.0), step(120)), None);
}

#[test]
fn atlas_uses_both_halves_of_a_crop_and_rejects_a_tie() {
    let board = |seed: u32| {
        let mut state = seed;
        std::array::from_fn(|_| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 5) & ((1 << SIDE) - 1)
        })
    };
    let (left, right) = (board(11), board(19));
    let cols = 12;
    let rows = 12;
    let mut cells = Vec::new();
    for y in 4..4+rows {
        for x in 15..15+cols {
            let bits = if x < SIDE { left[y] } else { right[y] };
            cells.push(Some(Cell {
                contrast: 0.0,
                presence: if bits & (1 << (x % SIDE)) == 0 { -0.7 } else { 1.0 },
                blue: 0.0, gold: 0.0,
            }));
        }
    }
    let grid = Grid { x: 0.0, y: 0.0, pitch: 36.0, cols, rows, cells };
    let mut atlas = Atlas { boards: vec![([0,0],left), ([21,0],right)], min: [0,0], max: [21,0] };
    assert_eq!(atlas.origin(&grid), Some((-15,-4)));
    atlas.boards.extend([([0,21],left), ([21,21],right)]);
    atlas.max[1] = 21;
    assert_eq!(atlas.origin(&grid), None);
}

#[test]
#[ignore = "requires 25BM board captures and recorded seam animation"]
fn replay_atlas_and_stationary_camera() {
    let dir = std::path::PathBuf::from(std::env::var_os("D4_PARAGON_REPLAY").unwrap());
    let capture = std::path::PathBuf::from(std::env::var_os("D4_PARAGON_STATIC").unwrap());
    let build = BuildData::load(&dir.join("build.json")).unwrap();
    let variant = build.variants.iter().find(|v| v.name == "开荒《旋风斩》").unwrap();
    let models = models_for(&build);
    let plans = planned_boards(variant, &models).unwrap();
    let atlas = Atlas::new(&plans, &models);
    assert_eq!(plans.len(), 5);
    let load = |path| {
        let img = image::open(path).unwrap().to_rgba8();
        let (w,h) = img.dimensions();
        let mut pixels = img.into_raw();
        for p in pixels.chunks_exact_mut(4) { p.swap(0, 2); }
        (pixels, w as usize, h as usize)
    };
    for plan in &plans {
        let file = dir.join(format!("{}.jpg", plan.board.id));
        if !file.exists() { continue; }
        let (pixels,width,height) = load(file);
        let f = Frame { pixels: &pixels, width, height };
        let Some(CharacterTab::Paragon(field)) = f.character_tab() else { panic!("tab") };
        let grid = f.grid(field).unwrap();
        let (x,y) = atlas.origin(&grid).expect("unambiguous global solution");
        let [dx,dy] = plan.position.map(|p| p * SIDE as i32);
        let m = match_board(&grid, &models, x+dx, y+dy).unwrap();
        assert!(same_board(&m,plan), "world location for {}", plan.board.id);
        println!("world {} origin=({x},{y})", m.board.id);
    }
    let mut files: Vec<_> = std::fs::read_dir(&capture).unwrap().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "jpg")).collect();
    files.sort();
    assert!(files.len() >= 10);
    let mut tracker = ParagonTracking::default();
    let mut first = None;
    let mut max_shift = 0.0f32;
    let mut minimum = usize::MAX;
    let mut maximum = 0;
    let mut identical = 0;
    let mut previous_view = None;
    for (index, file) in files.iter().enumerate() {
        let (pixels,width,height) = load(file.clone());
        let frame = Frame { pixels: &pixels, width, height };
        let Some(CharacterTab::Paragon(field)) = frame.character_tab() else { panic!("tab") };
        let button_down = index > 0 && index < files.len() - 1;
        let view = tracker.view(&frame,field,&build,variant,true,((0.0,0.0), button_down));
        let p = tracker.pose.expect("pose");
        let reference = *first.get_or_insert((p.tx,p.ty));
        max_shift = max_shift.max((p.tx-reference.0).hypot(p.ty-reference.1));
        minimum = minimum.min(view.marks.len());
        maximum = maximum.max(view.marks.len());
        identical += usize::from(previous_view.as_ref() == Some(&view));
        previous_view = Some(view);
        assert!(tracker.atlas_verified, "expected multi-board agreement at {}",file.display());
    }
    println!("stationary frames={} marks={minimum}..{maximum} max_pose_delta={max_shift:.2}px equal_views={identical}",files.len());
    assert!(minimum > 0 && max_shift <= 2.0);
    if let Some(file) = std::env::var_os("D4_PARAGON_MOVED") {
        let (pixels,width,height) = load(file.into());
        let moved = Frame { pixels: &pixels, width, height };
        assert!(!tracker.node_reference.as_ref().unwrap().agrees(&moved));
    }
}

/// D4_PARAGON_REPLAY points to a directory with build.json and one
/// <board-id>.jpg per board, captured with the markers hidden.
#[test]
#[ignore = "requires real game screenshots"]
fn benchmark_board_localization() {
    let dir = std::path::PathBuf::from(std::env::var_os("D4_PARAGON_REPLAY").unwrap());
    let build = BuildData::load(&dir.join("build.json")).unwrap();
    let models = models_for(&build);
    let mut tested = 0;
    for board in build.paragon_boards.keys() {
        let file = dir.join(format!("{board}.jpg"));
        if !file.is_file() {
            continue;
        }
        let img = image::open(file).unwrap().to_rgba8();
        let (w, h) = img.dimensions();
        let mut pixels = img.into_raw();
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let frame = Frame { pixels: &pixels, width: w as usize, height: h as usize };
        let Some(CharacterTab::Paragon(field)) = frame.character_tab() else { panic!("paragon tab missing") };
        let mut durations = Vec::new();
        let mut hits = 0;
        for sample in 0..41 {
            let start = Instant::now();
            let result = locate(&frame, field, &models);
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            if sample > 0 {
                durations.push(ms);
                if result.is_some_and(|(_, matches)| matches.iter().any(|m| m.board.id == board)) {
                    hits += 1;
                }
            }
        }
        durations.sort_by(f64::total_cmp);
        println!("{board} found={hits}/40 p50={:.2}ms p95={:.2}ms", durations[19], durations[37]);
        assert_eq!(hits, 40, "expected {board} in every timed replay");
        tested += 1;
    }
    assert!(tested > 0, "no board screenshots available");
}

#[test]
fn two_entrances_must_resolve_to_the_same_board_position() {
    let mut variant: BuildVariant = serde_json::from_str(r#"{
            "name":"two entrances","nodes":[],"totalPoints":0,"paragonTopologyComplete":true,
            "paragon":[
                {"id":"root","rotation":0,"selected":[],"glyphs":[]},
                {"id":"north","rotation":0,"selected":[],"glyphs":[],"connection":{"parent":"root","direction":[0,-1]}},
                {"id":"east","rotation":0,"selected":[],"glyphs":[],"connection":{"parent":"root","direction":[1,0]}},
                {"id":"both","rotation":0,"selected":[],"glyphs":[],"connections":[
                    {"parent":"north","direction":[1,0]},{"parent":"east","direction":[0,-1]}]}
            ]}"#).unwrap();
    let mut cells = [0; SIDE * SIDE];
    for side in 0..4 {
        let (x, y) = gate_cell(side);
        cells[y as usize * SIDE + x as usize] = GATE;
    }
    let mut models = ["root", "north", "east", "both"].map(|id| Rotated { id, rotation: 0, cells });
    models[0].cells[10 * SIDE + 10] = START;
    let plans = planned_boards(&variant, &models).unwrap();
    assert_eq!(plans[3].position, [1, -1]);
    assert_eq!(plans[3].neighbors, [None, None, Some(2), Some(1)]);
    assert_eq!(plans[1].neighbors[1], Some(3));
    assert_eq!(plans[2].neighbors[0], Some(3));
    variant.paragon[3].connections[1].direction = [0, 1];
    assert!(planned_boards(&variant, &models).is_none());
}

#[test]
fn verifies_each_gate_against_the_expected_neighbor() {
    let boards = [
        ParagonBoard { id: "root".into(), rotation: 0, selected: vec![], glyphs: vec![], connection: None, connections: vec![] },
        ParagonBoard { id: "child".into(), rotation: 2, selected: vec![], glyphs: vec![], connection: None, connections: vec![] },
    ];
    let plans = [
        PlannedBoard { board: &boards[0], position: [0, 0], neighbors: [Some(1), None, None, None] },
        PlannedBoard { board: &boards[1], position: [0, -1], neighbors: [None, None, Some(0), None] },
    ];
    let mut cells = [0; SIDE * SIDE];
    cells[10] = GATE;
    cells[10 * SIDE + 20] = GATE;
    cells[20 * SIDE + 10] = GATE;
    let root = Rotated { id: "root", rotation: 0, cells };
    let child = Rotated { id: "child", rotation: 2, cells };
    let turned = Rotated { id: "child", rotation: 1, cells };
    let other = Rotated { id: "other", rotation: 2, cells };
    let root_match = Match { x: 0, y: 0, board: &root, score: 1.5 };
    let check = |board, x, y, east_facing, north_facing| {
        let neighbors = [Match { x, y, board, score: 1.5 }];
        connections_verified(&connection_states(&root_match, &plans[0], &plans, &neighbors, |_| false, |x, y| {
            match (x, y) {
                (10, 0) | (20, 10) => Gate::Active,
                (10, -1) => north_facing,
                (21, 10) => east_facing,
                (10, 20) => Gate::Inactive,
                (10, 21) => Gate::Empty,
                _ => Gate::Unknown,
            }
        }))
    };
    assert!(check(&child, 0, -21, Gate::Empty, Gate::Active));
    assert!(!check(&turned, 0, -21, Gate::Empty, Gate::Active));
    assert!(!check(&other, 0, -21, Gate::Empty, Gate::Active));
    assert!(!check(&child, 21, 0, Gate::Active, Gate::Empty));
    assert!(!check(&child, 0, -21, Gate::Active, Gate::Active));
    assert!(!check(&child, 0, -21, Gate::Empty, Gate::Inactive));
    assert!(!check(&child, 0, -21, Gate::Unknown, Gate::Active));
    let gate_at = |x, y| match (x, y) {
        (10, 0) | (10, -1) => Gate::Active,
        _ => Gate::Unknown,
    };
    let observed = connection_states(&root_match, &plans[0], &plans, &[], |i| i == 1, gate_at);
    assert!(matches!(observed[0], ConnectionState::Linked));
    let attached = [Match { x: 0, y: -21, board: &child, score: 1.5 }];
    let one_lit = |x, y| if (x, y) == (10, -1) { Gate::Inactive } else { gate_at(x, y) };
    let observed = connection_states(&root_match, &plans[0], &plans, &attached, |_| false, one_lit);
    assert!(matches!(observed[0], ConnectionState::Aligned));
    let unseen = connection_states(&root_match, &plans[0], &plans, &[], |_| true, one_lit);
    assert!(!matches!(unseen[0], ConnectionState::Aligned | ConnectionState::Linked));
    let wrong = [Match { x: 0, y: -21, board: &turned, score: 1.5 }];
    let observed = connection_states(&root_match, &plans[0], &plans, &wrong, |_| true, gate_at);
    assert!(matches!(observed[0], ConnectionState::Conflict));
}

#[test]
fn accumulates_visible_connections_without_hiding_a_conflict() {
    use ConnectionState::*;

    let first = [Linked, Unknown, Empty, Unknown];
    assert!(!connections_verified(&first));
    let second = [Unknown, Empty, Unknown, Linked];
    let joined = complete_connections(second, Some(first));
    assert!(connections_verified(&joined));
    assert!(matches!(joined, [Linked, Empty, Empty, Linked]));

    let obscured = complete_connections([Unknown; 4], Some(joined));
    assert!(connections_verified(&obscured));
    let contradicted = complete_connections([Conflict, Unknown, Unknown, Unknown], Some(joined));
    assert!(!connections_verified(&contradicted));
    let refunded = complete_connections([Pending(false), Unknown, Unknown, Unknown], Some(joined));
    assert!(matches!(refunded, [Pending(false), Empty, Empty, Linked]));

    let mut tracking = ParagonTracking::default();
    tracking.connections.insert("root".into(), joined);
    tracking.clear();
    assert!(tracking.connections.is_empty());
}

#[test]
fn isolated_red_patches_are_not_tabs() {
    let (width, height) = (800, 450);
    for (x, y) in [(384,18),(420,18),(638,45),(674,45)] {
        let mut pixels = vec![0; width * height * 4];
        for row in y - 6..=y + 6 {
            for column in x - 8..=x + 8 {
                pixels[(row * width + column) * 4 + 2] = 180;
            }
        }
        let frame = Frame { pixels: &pixels, width, height };
        assert!(frame.character_tab().is_none());
    }
    let blank = vec![0; width * height * 4];
    assert!(Frame { pixels: &blank, width, height }.character_tab().is_none());

    // The hover effect covers the tab center while leaving some red at the edge.
    let mut pixels = blank;
    for row in 39..=51 {
        for column in 621..=628 {
            pixels[(row * width + column) * 4 + 2] = 180;
        }
        for column in 633..=644 {
            pixels[(row * width + column) * 4] = 180;
        }
    }
    let frame = Frame { pixels: &pixels, width, height };
    assert!(frame.character_tab().is_none());
}

#[test]
fn a_loaded_plan_needs_class_confirmation_before_positioning() {
    let build: BuildData = serde_json::from_value(serde_json::json!({
        "bd": "test",
        "title": "test",
        "variants": [{
            "name": "test",
            "totalPoints": 0,
            "nodes": [],
            "paragon": [{"id": "board", "rotation": 0, "selected": [[10, 10]], "glyphs": []}],
        }],
    })).unwrap();
    let field = Field { clip: RectI { x: 0, y: 0, w: 1, h: 1 }, full: false };
    let frame = Frame { pixels: &[0; 4], width: 1, height: 1 };
    let mut tracking = ParagonTracking::default();
    let pointer = ((0.0, 0.0), false);
    let waiting = tracking.view(&frame, field, &build, &build.variants[0], false, pointer);
    assert!(waiting.needs_class_confirmation);
    assert!(waiting.marks.is_empty());
    assert!(!tracking.view(&frame, field, &build, &build.variants[0], true, pointer).needs_class_confirmation);
}
