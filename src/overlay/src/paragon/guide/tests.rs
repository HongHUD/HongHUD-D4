use super::*;

#[test]
fn preview_requires_current_gate_parent_and_attach_action() {
    use PreviewConnection::*;
    for parent in [false, true] {
        for button in [false, true] {
            let status = |gate| PreviewConnection::observe(gate, parent, button);
            assert_eq!(status(Gate::Unknown), CheckGate);
            assert_eq!(status(Gate::Empty), CheckGate);
            assert_eq!(status(Gate::Inactive), if parent { Unlock } else { CheckParent });
            let expected = match (parent, button) {
                (false, _) => CheckParent,
                (true, false) => CheckButton,
                (true, true) => Attach,
            };
            assert_eq!(status(Gate::Active), expected);
        }
    }
}

#[test]
fn square_preview_preserves_the_measured_centre_after_cropping() {
    for (col, row) in [(0, 0), (-5, 3), (11, -8)] {
        let fit = Alignment { x: 70.0, y: 95.0, step_x: 39.8, step_y: 40.2 };
        let (x, y, pitch) = square_preview(&fit, col, row);
        let (cx, cy) = fit.point(col + 10, row + 10);
        assert_eq!(pitch, 40.0);
        assert!((x + pitch * 10.0 - cx).abs() < 0.001);
        assert!((y + pitch * 10.0 - cy).abs() < 0.001);
        for (gx, gy) in [(0, 10), (10, 0), (20, 10), (10, 20)] {
            let (tx, ty) = fit.point(col + gx, row + gy);
            assert!((x + pitch * gx as f32 - tx).hypot(y + pitch * gy as f32 - ty) < 2.01);
        }
    }
}

#[test]
fn hover_footer_stops_at_the_card_even_when_one_end_of_a_seam_is_hidden() {
    for (start, end, footer) in [(410, 632, true), (365, 632, false), (410, 680, false)] {
        let mut pixels = vec![20; 1024 * 576 * 4];
        for y in 150..290 {
            for x in 410..632 {
                let at = (y * 1024 + x) * 4;
                pixels[at..at + 3].fill(if !(412..630).contains(&x) { 95 } else { 36 });
            }
        }
        for x in start..end {
            // Slight vertical variation outside the card mimics the
            // changing contrast of the board behind a translucent cloud.
            let y = if (410..632).contains(&x) { 330 } else { 331 };
            let at = (y * 1024 + x) * 4;
            pixels[at..at + 3].fill(95);
        }
        let frame = Frame { pixels: &pixels, width: 1024, height: 576 };
        let card = hover_card(&frame, (500.0, 250.0)).unwrap();
        assert_eq!(card.y + card.h >= 330, footer);
        assert!(card.y + card.h >= 290);
    }
}

const TITLE: RectI = RectI { x: 1, y: 1, w: 6, h: 4 };

fn delayed_picker() -> (ParagonGuide, Receiver<NameJob>, SyncSender<(u64, Option<String>)>) {
    let (input, jobs) = mpsc::sync_channel(1);
    let (results, output) = mpsc::sync_channel(1);
    (ParagonGuide::with_reader(NameReader::with_channels(input, output)), jobs, results)
}

#[test]
fn title_ignores_sparkles_but_invalidates_a_changed_stroke() {
    let (mut guide, jobs, results) = delayed_picker();
    let mut pixels = [119; 16 * 8 * 4];
    let read = |pixels: &[u8], guide: &mut ParagonGuide| {
        let frame = Frame { pixels, width: 16, height: 8 };
        guide.reader.title(&frame, TITLE, "board", false).map(str::to_owned)
    };
    assert!(read(&pixels, &mut guide).is_none());
    let job = jobs.try_recv().unwrap();
    pixels.fill(124);
    pixels[17 * 4] = 250;
    assert!(read(&pixels, &mut guide).is_none());
    results.send((job.generation, Some("同盘".into()))).unwrap();
    guide.poll_background();
    assert_eq!(read(&pixels, &mut guide).as_deref(), Some("同盘"));
    assert!(jobs.try_recv().is_err());
    pixels[18 * 4..22 * 4].fill(224);
    assert!(read(&pixels, &mut guide).is_none());
    assert_ne!(jobs.try_recv().unwrap().generation, job.generation);
}

#[test]
fn closed_picker_drains_late_title_without_waking_the_board() {
    let (mut guide, jobs, results) = delayed_picker();
    let frame = Frame { pixels: &[0; 16 * 8 * 4], width: 16, height: 8 };
    assert_eq!(guide.reader.title(&frame, TITLE, "board", false), None);
    let old = jobs.try_recv().unwrap();
    guide.poll_background();
    assert!(!guide.needs_update(), "in-flight OCR must not busy-spin the board");
    guide.clear_modal();
    results.send((old.generation, Some("旧盘".into()))).unwrap();
    guide.poll_background();
    assert!(!guide.reader.running && !guide.needs_update());
    assert_eq!(guide.reader.title(&frame, TITLE, "board", false), None);
    let new = jobs.try_recv().unwrap();
    assert_ne!(old.generation, new.generation);
    results.send((new.generation, Some("新盘".into()))).unwrap();
    guide.poll_background();
    assert!(guide.needs_update());
    assert_eq!(guide.reader.title(&frame, TITLE, "board", false), Some("新盘"));
    assert!(!guide.needs_update());
    assert!(jobs.try_recv().is_err());
    guide.clear();
    assert_eq!(guide.reader.title(&frame, TITLE, "board", false), None);
}

#[test]
fn same_pixels_after_reopening_reject_old_reply_and_schedule_only_latest_title() {
    let (mut guide, jobs, results) = delayed_picker();
    let frame = Frame { pixels: &[0; 16 * 8 * 4], width: 16, height: 8 };
    guide.reader.title(&frame, TITLE, "one", false);
    let old = jobs.try_recv().unwrap();
    guide.clear_modal();
    guide.reader.title(&frame, TITLE, "two", true);
    guide.reader.title(&frame, TITLE, "one", false);
    assert!(jobs.try_recv().is_err());
    results.send((old.generation, Some("旧盘".into()))).unwrap();
    guide.poll_background();
    assert!(guide.needs_update(), "a still picker needs one refresh after cancellation");
    assert_eq!(guide.reader.title(&frame, TITLE, "one", false), None);
    let new = jobs.try_recv().unwrap();
    assert_ne!(old.generation, new.generation);
    assert!(!guide.needs_update());
    results.send((new.generation, Some("当前盘".into()))).unwrap();
    guide.poll_background();
    assert_eq!(guide.reader.title(&frame, TITLE, "one", false), Some("当前盘"));
    assert_eq!(guide.reader.title(&frame, TITLE, "one", true), None);
    assert!(jobs.try_recv().is_ok());
}

#[test]
fn refund_press_and_release_discard_the_old_pose_and_in_flight_grid() {
    let mut cells = vec![1; SIDE * SIDE];
    cells[0] = super::super::START;
    let build: Arc<BuildData> = Arc::new(serde_json::from_value(serde_json::json!({
        "bd":"test", "title":"test", "paragonCatalogComplete":true,
        "paragonBoards":{"root":{"name":"起始盘","cells":cells}},
        "variants":[{"name":"test","totalPoints":0,"nodes":[],"paragonTopologyComplete":true,
            "paragon":[{"id":"root","rotation":0,"selected":[[10,10]],"glyphs":[]}]}]
    })).unwrap());
    let size = (SIDE + 1) * 32;
    let center = size / 2;
    let mut pixels = vec![0; size * size * 4];
    for y in center - 14..=center + 14 {
        for x in center - 14..=center + 14 {
            let radius = (x.abs_diff(center) as f32).hypot(y.abs_diff(center) as f32);
            if (radius - 12.0).abs() < 1.1 {
                let i = (y * size + x) * 4;
                pixels[i..i + 3].fill(255);
            }
        }
    }
    // Keep exactly the same visible rim throughout, including after refund.
    // Pixel matching alone would accept a reply captured before the press.
    let frame = Frame { pixels: &pixels, width: size, height: size };
    let field = Field { clip: RectI { x: 0, y: 0, w: size as i32, h: size as i32 }, full: true };
    let solved = || Solution::Grid(Some(GridSolution {
        alignment: Alignment { x: 32., y: 32., step_x: 32., step_y: 32. },
        matches: vec![(0, 0, "root".into(), 0, 1.)],
        origin: Some((0, 0)),
    }));
    let update = |guide: &mut ParagonGuide, pressed| {
        let cursor = (center as f32, size as f32 * 0.972);
        guide.update(&frame, field, &build, &build.variants[0], true, cursor, pressed)
    };
    // A partial build may mark its own visible nodes, never a guessed
    // attachment. Changing the requested rotation invalidates the match.
    let mut partial = build.variants[0].clone();
    partial.paragon_topology_complete = false;
    partial.paragon_partial = true;
    let (mut single, _, _) = delayed_picker();
    single.enable_background(build.clone(), 0).unwrap();
    let search = single.search.as_mut().unwrap();
    search.observe(&frame, field, None);
    search.result = Some(solved());
    let view = single.update(&frame, field, &build, &partial, true, (0., 0.), false);
    assert_eq!(view.marks.len(), 1);
    assert!(view.portals.is_empty());
    partial.paragon[0].rotation = 1;
    assert!(single.update(&frame, field, &build, &partial, true, (0., 0.), false).marks.is_empty());
    let (mut guide, _, _) = delayed_picker();
    guide.enable_background(build.clone(), 0).unwrap();
    let search = guide.search.as_mut().unwrap();
    search.observe(&frame, field, None);
    search.result = Some(solved());
    assert_eq!(update(&mut guide, false).marks.len(), 1);

    let (started, entered) = mpsc::channel();
    let (finish, wait) = mpsc::channel();
    guide.search.as_mut().unwrap().worker.submit(move |_| {
        started.send(()).unwrap();
        wait.recv().unwrap();
        solved()
    });
    entered.recv_timeout(Duration::from_secs(2)).unwrap();
    for pressed in [true, false] {
        assert!(update(&mut guide, pressed).marks.is_empty());
        assert!(guide.tracking.pose.is_none() && guide.tracking.connections.is_empty());
    }
    finish.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !guide.search.as_ref().unwrap().worker.ready() {
        guide.poll_background();
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    assert!(!guide.needs_update());
    assert!(update(&mut guide, false).marks.is_empty());
    guide.search.as_mut().unwrap().result = Some(solved());
    assert_eq!(update(&mut guide, false).marks.len(), 1, "fresh evidence must recover");
}

#[test]
fn failed_title_retries_after_backoff_and_a_stopped_worker_cannot_keep_waking() {
    let (mut guide, jobs, results) = delayed_picker();
    let frame = Frame { pixels: &[0; 16 * 8 * 4], width: 16, height: 8 };
    guide.reader.title(&frame, TITLE, "one", false);
    results.send((jobs.try_recv().unwrap().generation, None)).unwrap();
    guide.poll_background();
    guide.reader.title(&frame, TITLE, "one", false);
    assert!(!guide.needs_update() && jobs.try_recv().is_err());
    guide.reader.last.as_mut().unwrap().1 -= Duration::from_secs(2);
    assert!(guide.needs_update());
    guide.reader.title(&frame, TITLE, "one", false);
    assert!(jobs.try_recv().is_ok() && !guide.needs_update());
    drop(results);
    guide.poll_background();
    assert!(!guide.reader.running && !guide.needs_update());
}

#[test]
fn controller_picker_cannot_reuse_a_mouse_gate_without_a_visible_board() {
    let selection: crate::desktop_session::Selection = serde_json::from_str(
        include_str!("../../../../../test/fixtures/paragon/25bm-v5.json")).unwrap();
    let build = &selection.build;
    let variant = &build.variants[selection.variant];
    let (mut guide, jobs, results) = delayed_picker();
    let mut image = image::open("../../test/fixtures/paragon/eternal-paragon-center.png").unwrap().into_rgba8();
    for p in image.pixels_mut() { p.0.swap(0, 2); }
    let (w, h) = (2560usize, 1440usize);
    let cursor = (2094., 663.);
    let update = |guide: &mut ParagonGuide, pixels: &[u8]| {
        let frame = Frame { pixels, width: w, height: h };
        let class = crate::ClassFrame::new(pixels, w, h).unwrap();
        let crate::scene::Scene::Paragon(field) = crate::scene::classify(&frame, class)
            else { panic!("expected a board or picker"); };
        guide.update(&frame, field, build, variant, true, cursor, false)
    };
    let board = update(&mut guide, image.as_raw());
    assert_eq!(board.portals.len(), 1);
    // Same screen, same pointer. Neither picker shows a centred board.
    let picker = |controller| {
        let mut pixels = vec![0; w*h*4];
        let mut paint = |cx: usize, cy: usize, dx, dy, bgr: [u8;3]| {
            for y in cy-dy..=cy+dy {
                for x in cx-dx..=cx+dx {
                    let i = (y*w+x)*4;
                    pixels[i..i+3].copy_from_slice(&bgr);
                }
            }
        };
        paint(2119, 163, 336, 10, [200;3]);
        if controller {
            paint(2017,1260,12,12,[63,188,237]);
            paint(2155,1260,12,12,[55,48,224]);
        } else {
            for x in [2019,2217] {
                paint(x,1256,84,24,[40,40,170]);
            }
        }
        pixels
    };
    let mouse = picker(false);
    let pad = picker(true);
    update(&mut guide, &mouse);
    let title = jobs.try_recv().unwrap();
    results.send((title.generation,Some("血怒".into()))).unwrap();
    guide.poll_background();
    let first = update(&mut guide, &mouse);
    assert_eq!(first.controls.len(), 2);
    let handed = update(&mut guide, &pad);
    assert!(handed.controls.is_empty());
    if let Ok(next) = jobs.try_recv() {
        results.send((next.generation, Some("血怒".into()))).unwrap();
        guide.poll_background();
    }
    let again = update(&mut guide, &pad);
    assert!(again.controls.is_empty() && guide.source.is_none(),
        "controller has no centred gate but got {:?} {:?}", again.instruction, again.controls);
    // Isolate the return transition by supplying a solved gate. Only the
    // picker artwork and title reply are simulated; this is not a test of
    // the controller lattice solver or of physical input.
    guide.source = board.portals.first().cloned();
    update(&mut guide, &pad);
    let next = jobs.try_recv().unwrap();
    results.send((next.generation, Some("血怒".into()))).unwrap();
    guide.poll_background();
    let confirmed = update(&mut guide, &pad);
    assert!(confirmed.instruction.as_deref().unwrap().contains("按 Y 预览"));
    let [_, preview] = confirmed.controls.as_slice() else { panic!("expected name and Y action") };
    // Keep a 3px stroke outside the Y badge and away from B.
    assert!(preview.x + 3 < 2017 - 12 && preview.y + 3 < 1260 - 12);
    assert!(preview.x + preview.w - 3 > 2017 + 12 && preview.y + preview.h - 3 > 1260 + 12);
    assert!(preview.x + preview.w + 3 < 2155 - 12);
    let back = update(&mut guide, &mouse);
    assert!(back.controls.is_empty() && guide.source.is_none());
}

#[test]
fn controller_picker_requires_both_action_badges_and_the_panel_header() {
    let (w, h) = (1280usize, 720usize);
    let mut pixels = vec![0; w * h * 4];
    let panel = w as f32 - h as f32 * 0.306;
    let picker = |pixels: &[u8]| {
        let frame = Frame { pixels, width: w, height: h };
        ParagonGuide::modal_field(&frame).and_then(|field| modal(&frame, field))
    };
    for (x, y, half_width, color) in [
        (panel, h as f32 * 0.113, 170, [200, 200, 200]),
        (w as f32 - h as f32 * 0.377, h as f32 * 0.875, 5, [63, 188, 237]),
        (w as f32 - h as f32 * 0.281, h as f32 * 0.875, 5, [55, 48, 224]),
    ] {
        assert!(picker(&pixels).is_none());
        for row in y as usize - 5..=y as usize + 5 {
            for col in x as usize - half_width..=x as usize + half_width {
                let i = (row * w + col) * 4;
                pixels[i..i + 3].copy_from_slice(&color);
            }
        }
    }
    assert!(matches!(picker(&pixels), Some(Modal::Picker { controller: true, .. })));
    // A conflicting skill tab cannot override the picker controls.
    for y in 22..=36 {
        for x in 605..=625 {
            pixels[(y * w + x) * 4 + 2] = 180;
        }
    }
    let frame = Frame { pixels: &pixels, width: w, height: h };
    assert!(frame.tree_tab(true).is_none());
    let class = crate::character_class::ClassFrame::new(&pixels, w, h).unwrap();
    let field = ParagonGuide::modal_field(&frame).unwrap();
    assert_eq!(crate::scene::classify(&frame, class), crate::scene::Scene::Paragon(field));
}

// Replay a matching controller picker and correctly rotated preview with part of its parent visible.
// Supply the session selection.json, both screenshots and the packaged OCR runtime.
#[test]
#[ignore = "requires D4_PARAGON_SELECTION, D4_PARAGON_PICKER and D4_PARAGON_PREVIEW captures and onnxruntime.dll next to the test executable"]
fn replay_controller_picker_and_preview() {
    let path = |key| PathBuf::from(std::env::var_os(key).unwrap());
    let selection: crate::desktop_session::Selection = serde_json::from_slice(
        &std::fs::read(path("D4_PARAGON_SELECTION")).unwrap()
    ).unwrap();
    let build = &selection.build;
    let variant = &build.variants[selection.variant];
    let data = Path::new("../../data");
    let _equipment_worker = OcrWorker::start(&data.join("assets/ocr")).unwrap();
    let mut guide = ParagonGuide::new(data);
    for capture in ["D4_PARAGON_PICKER", "D4_PARAGON_PREVIEW"] {
        let mut img = image::open(path(capture)).unwrap().to_rgba8();
        for p in img.pixels_mut() { p.0.swap(0, 2); }
        let frame = Frame { pixels: img.as_raw(), width: img.width() as usize, height: img.height() as usize };
        let class = crate::character_class::ClassFrame::new(frame.pixels, frame.width, frame.height).unwrap();
        let crate::scene::Scene::Paragon(field) = crate::scene::classify(&frame, class)
            else { panic!("expected paragon tab in {capture}"); };
        let update = |g: &mut ParagonGuide, v: &BuildVariant| g.update(&frame, field, build, v, true, (0.0, 0.0), false);
        let mut view = update(&mut guide, variant);
        match modal(&frame, field).unwrap() {
            Modal::Picker { name, preview, controller } => {
                assert!(controller);
                let deadline = Instant::now() + Duration::from_secs(5);
                while guide.reader.running && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(15));
                    guide.poll_background();
                    if guide.needs_update() {
                        view = update(&mut guide, variant);
                    }
                }
                assert_eq!(view.controls, [name, preview]);
            }
            Modal::Preview { rotate, .. } => {
                let id = &guide.source.as_ref().expect("picker gate").target;
                let index = variant.paragon.iter().position(|b| &b.id == id).unwrap();
                let child = &variant.paragon[index];
                let link = child.connection.as_ref().unwrap();
                let parent = variant.paragon.iter().find(|b| b.id == link.parent).unwrap();
                let models = models_for(build);
                let (_, x, y, pitch) = preview_model(&frame, &models, &PreviewMask::new(&frame,(0.0,0.0))).unwrap();
                let field = preview_field(&frame);
                let expected = |board: &ParagonBoard, offset: [i32; 2]| {
                    board.selected.iter().filter_map(|&[r,c]| {
                        let (r,c) = super::super::rotate(r as usize, c as usize, board.rotation);
                        let col = c as i32 + offset[0] * SIDE as i32;
                        let row = r as i32 + offset[1] * SIDE as i32;
                        let (cx,cy) = (x + col as f32 * pitch, y + row as f32 * pitch);
                        (field.covers(cx,cy,&frame) && !preview_title_covers(&frame,cx,cy)).then_some((col,row))
                    }).collect::<std::collections::BTreeSet<_>>()
                };
                let child_cells = expected(child, [0,0]);
                let parent_cells = expected(parent, link.direction.map(|v| -v));
                let actual = |v: &ParagonView| v.visible_marks(frame.width as i32, frame.height as i32)
                    .map(|(_, (cx,cy))| (((cx - 0.5 - x) / pitch).round() as i32,
                                          ((cy - 0.5 - y) / pitch).round() as i32))
                    .collect::<std::collections::BTreeSet<_>>();
                assert!(!child_cells.is_empty() && !parent_cells.is_empty());
                assert_eq!(actual(&view), &child_cells | &parent_cells);
                assert_eq!(view.marks.len(), child_cells.len() + parent_cells.len());
                println!("child={} parent={}", child_cells.len(), parent_cells.len());
                let mut turned = variant.clone();
                turned.paragon[index].rotation = (child.rotation + 1) % 4;
                let wrong = update(&mut guide, &turned);
                assert_eq!(actual(&wrong), parent_cells);
                assert_eq!(wrong.controls, [rotate]);
                guide.clear();
                let direct = actual(&update(&mut guide, variant));
                assert!(child_cells.is_subset(&direct));
                assert!(direct == child_cells || direct == actual(&view));
                println!("direct preview matched {} cells", direct.len());
            }
        }
    }
}

#[test]
fn tooltip_requires_two_matching_rails_and_a_flat_panel() {
    let (width, height) = (1024, 576);
    let mut pixels = vec![10; width * height * 4];
    for y in 140..275 {
        for x in 300..=570 {
            let value = if x <= 302 || x >= 568 { 82 } else { 36 };
            let i = (y * width + x) * 4;
            pixels[i..i + 3].fill(value);
        }
    }
    let find = |p: &[u8]| hover_card(&Frame { pixels: p, width, height }, (590.0, 290.0));
    let card = find(&pixels).expect("tooltip");
    assert!(card.x <= 302 && card.x + card.w >= 568);
    assert!(card.y <= 145 && card.y + card.h >= 270);
    for x in 302..568 {
        let i = (306 * width + x) * 4;
        pixels[i..i + 3].fill(72);
    }
    let with_footer = find(&pixels).unwrap();
    assert!(with_footer.y + with_footer.h >= 306);
    // A board-wide horizontal edge below the card is not the action footer.
    for x in 30..1000 {
        let i = (306 * width + x) * 4;
        pixels[i..i + 3].fill(72);
    }
    let above_rail = find(&pixels).unwrap();
    assert!(above_rail.y + above_rail.h < 306);
    for y in 140..275 {
        for x in 568..=570 {
            let i = (y * width + x) * 4;
            pixels[i..i + 3].fill(36);
        }
    }
    assert!(find(&pixels).is_none());
}

#[test]
fn reads_the_board_name_independently_of_its_list_position() {
    assert!(title_matches("战争使者 2/7", "战争使者"));
    assert!(title_matches("战争使者4/9", "战争使者"));
    assert!(!title_matches("武器大师 2/7", "战争使者"));
    assert!(!title_matches("战争使者额外 2/7", "战争使者"));
}
