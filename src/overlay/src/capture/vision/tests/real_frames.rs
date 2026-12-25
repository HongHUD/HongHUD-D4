//! Opt-in replay through the production entry points. Never transform a frame,
//! infer a label from the detector, or advance a session between unrelated files.
use super::*;
use crate::capture::{whispers, CaptureStatus, GameWindows, ScreenCapturer};
use std::{fs, io::Write, path::PathBuf, time::Duration};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    id: String,
    path: String,
    // Left, top, width and height measured in the source capture.
    client: [usize; 4],
    scene: Option<String>,
    vote: Option<String>,
    #[serde(default)]
    check_tree: bool,
    // A manually inspected edge view with no reliable anchors may explicitly
    // require *no* lock or marks. Never infer this flag from the algorithm.
    tree_lock: Option<bool>,
    // Manual point inside the *text* line and presence of the ordinary
    // hollow diamond, independent of the OCR rectangle or its card order.
    #[serde(default)]
    bullet_rows: Vec<(i32, i32, bool)>,
    // Manually reviewed gutter only. No inference of affix, grade or slot.
    #[serde(default)]
    marker_rows: Vec<(i32, i32, String)>,
}

fn classify(p: &[u8], (w, h): (usize, usize), evidence: Evidence) -> crate::scene::Scene {
    let mut class = ClassFrame::new(p, w, h).unwrap();
    class.gpu = Some(evidence);
    let frame = crate::paragon::Frame {
        pixels: p,
        width: w,
        height: h,
    };
    crate::scene::classify(&frame, class)
}

// A player screenshot can show the complete skill panel without carrying
// measured WGC client metadata. Keep this separate from client-size checks.
#[test]
#[ignore = "requires an original Sorcerer panel image, real guide and reviewed visible goal IDs"]
fn enchant_panel() {
    let (pixels, size) = load(&std::env::var("D4_ENCHANT_IMAGE").unwrap());
    let guide = PathBuf::from(std::env::var_os("D4_REAL_TREE_GUIDE").unwrap());
    let expected: Vec<u32> =
        serde_json::from_str(&std::env::var("D4_ENCHANT_VISIBLE").unwrap()).unwrap();
    let mut gpu = Hardware::new();
    let src = gpu.upload(&pixels, size);
    let view = crate::matcher::ViewKind::Panel;
    assert_eq!(classify(&pixels, size, gpu.run(&src, size)), crate::scene::Scene::SkillTree(view));
    let frame = crate::icon_rim::RimFrame { pixels: &pixels, width: size.0, height: size.1 };
    let draw = crate::overlay::real_tree::inspect(&frame, &guide, view);
    println!("{draw}");
    assert_eq!(draw["locked"], true);
    assert_eq!(draw["control_ink"], serde_json::json!([0]));
    let mut found: Vec<(u32, [bool; 4])> =
        serde_json::from_value(draw["enchant_corners"].clone()).unwrap();
    found.sort_unstable();
    let mut wanted: Vec<_> = expected.into_iter().map(|id| (id, [true; 4])).collect();
    wanted.sort_unstable();
    assert_eq!(found, wanted);
}

#[test]
#[ignore = "requires a verified D4_REAL_FRAMES manifest and D3D11 hardware"]
fn replay() {
    let inputs: Vec<Input> =
        serde_json::from_slice(&fs::read(std::env::var_os("D4_REAL_FRAMES").unwrap()).unwrap())
            .unwrap();
    assert!(!inputs.is_empty());
    if inputs.iter().any(|i| i.check_tree) {
        let guide =
            std::env::var_os("D4_REAL_TREE_GUIDE").expect("check_tree requires D4_REAL_TREE_GUIDE");
        assert!(PathBuf::from(guide).is_file(), "missing tree selection");
    }
    let mut log = fs::File::create_new(std::env::var_os("D4_REAL_RESULTS").unwrap()).unwrap();
    let mut gpu = Hardware::new();
    let mut world = whispers::Detector::new(&gpu.dev).unwrap();
    let mut pixels = Vec::new();
    let mut errors = Vec::new();
    let mut reference = std::env::var_os("D4_REAL_COMPARE_CPU").map(|_| Reader::default());
    let mut cards = std::env::var_os("D4_REAL_OCR")
        .map(|assets| crate::native_ocr::OcrWorker::start(std::path::Path::new(&assets)).unwrap());
    let mut panels = std::env::var_os("D4_REAL_OCR").map(|assets| {
        crate::native_ocr::OcrWorker::start_paragon(std::path::Path::new(&assets)).unwrap()
    });
    let mut ids = std::collections::HashSet::new();
    for Input {
        id,
        path,
        client: [x, y, w, h],
        scene,
        vote,
        check_tree,
        tree_lock,
        bullet_rows,
        marker_rows,
    } in inputs
    {
        let (p, source) = load(&path);
        assert!(
            ids.insert(id.clone()) && !id.is_empty(),
            "duplicate or empty id {id}"
        );
        assert!(
            w >= 320 && h >= 240 && w <= source.0 && h <= source.1,
            "{id}: invalid dimensions"
        );
        assert!(
            x <= source.0 - w && y <= source.1 - h,
            "{id}: invalid client"
        );
        let src = gpu.upload(&p, source);
        let size = (w, h);
        let staging = whispers::texture(
            &gpu.dev,
            w as _,
            h as _,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            D3D11_BIND_FLAG(0),
            None,
        )
        .unwrap();
        let t = Instant::now();
        let vision = gpu
            .detector
            .dispatch(&gpu.dev, &gpu.ctx, &src, (x, y), size)
            .unwrap();
        let map = world
            .dispatch(&gpu.dev, &gpu.ctx, &src, (x, y), size)
            .unwrap();
        let region = D3D11_BOX {
            left: x as _,
            top: y as _,
            right: (x + w) as _,
            bottom: (y + h) as _,
            front: 0,
            back: 1,
        };
        unsafe {
            gpu.ctx
                .CopySubresourceRegion(&staging, 0, 0, 0, 0, &src, 0, Some(&region));
            assert!(matches!(
                crate::capture::readback::receive(&gpu.ctx, &staging, size, &mut pixels),
                CaptureStatus::NewFrame
            ));
        }
        let mut found = if vision {
            gpu.detector.read(&gpu.ctx).unwrap()
        } else {
            Evidence::default()
        };
        found.set_whispers(if map {
            world.bounds(&gpu.ctx, size).unwrap()
        } else {
            None
        });
        let wall = t.elapsed().as_micros();
        let inside = |[x, y, width, height]: [i32; 4]| {
            x >= 0
                && y >= 0
                && width > 0
                && height > 0
                && x + width <= w as i32
                && y + height <= h as i32
        };
        if let Some(bar) = found.bar_pose {
            assert_eq!(bar.client, [w, h]);
            assert_eq!(
                bar.rails.map(|r| r != 0),
                bar.slot_bounds.map(|b| b.is_some()),
                "{id}: missing slot rectangle"
            );
            assert!(
                bar.slot_bounds.into_iter().flatten().all(inside),
                "{id}: slot outside client"
            );
        }
        if let Some(bounds) = found.whispers {
            assert!(
                inside(bounds.progress) && inside(bounds.tree),
                "{id}: map controls outside client"
            );
            assert!(
                bounds.progress[0] + bounds.progress[2] <= bounds.tree[0],
                "{id}: overlapping map controls"
            );
        }
        // Verify that GPU staging returned exactly the source client, even
        // when the raw capture includes window chrome. Outside timed work.
        assert!(
            pixels.chunks_exact(4 * w).enumerate().all(|(j, row)| {
                let at = ((y + j) * source.0 + x) * 4;
                row == &p[at..at + 4 * w]
            }),
            "{id}: changed client bytes"
        );
        let detected = classify(&pixels, size, found);
        let observed = format!("{detected:?}");
        let mut f = ClassFrame::new(&pixels, w, h).unwrap();
        f.gpu = Some(found);
        let inventory = serde_json::json!({"bag":f.equipment_visible(),"stash":f.stash_visible(),
            "gear":f.gear_column_visible(),"tabs":f.character_panel_visible(),"sockets":f.socketables_visible() && f.has_bag_art()});
        assert!(
            check_tree || tree_lock.is_none(),
            "{id}: tree_lock requires check_tree"
        );
        let drawn = check_tree.then(|| {
            assert_eq!(observed, "SkillTree(Fullscreen)", "{id}");
            let guide = PathBuf::from(
                std::env::var_os("D4_REAL_TREE_GUIDE")
                    .expect("check_tree requires D4_REAL_TREE_GUIDE"),
            );
            let draw = crate::overlay::real_tree::inspect(
                &crate::icon_rim::RimFrame {
                    pixels: &pixels,
                    width: w,
                    height: h,
                },
                &guide,
                crate::matcher::ViewKind::Fullscreen,
            );
            let expected_lock = tree_lock.unwrap_or(true);
            if draw["locked"] != expected_lock
                || draw["control_ink"]
                    .as_array()
                    .is_none_or(|c| c.len() != 5 || c.iter().any(|n| n != 0))
                || draw["nodes"]
                    .as_array()
                    .is_none_or(|r| r.is_empty() == expected_lock)
                || draw["canvas_ink"]
                    .as_u64()
                    .is_none_or(|n| (n > 0) != expected_lock)
            {
                errors.push(format!("{id}: tree inspection {draw}"));
            }
            draw
        });
        let controls = (observed == "SkillTree(Fullscreen)").then(|| {
            let frame=crate::icon_rim::RimFrame{pixels:&pixels,width:w,height:h};
            let now=Instant::now();
            let drawer=crate::skill_progress::drawer::bounds(&frame,crate::matcher::ViewKind::Fullscreen)?;
            let rect=|r:crate::matcher::RectI| [r.x,r.y,r.w,r.h];
            Some(serde_json::json!({"panel":rect(drawer.panel),"arrow":rect(drawer.arrow),
                "legend":rect(drawer.legend),"header_seen":drawer.header_seen,"legend_seen":drawer.legend_seen,
                "us":now.elapsed().as_micros()}))
        }).flatten();
        let page = crate::paragon::Frame {
            pixels: &pixels,
            width: w,
            height: h,
        };
        // One actual input, one new tracker. No invented second capture or
        // assumption about which character owns this board.
        let board_start = if matches!(detected, crate::scene::Scene::Paragon(_)) {
            let mut scenes = crate::scene::SceneTracker::default();
            scenes.observe_frame(detected, Some(f));
            let mut tracker = crate::character_class::ClassTracker::default();
            tracker.observe(&page, &scenes, true, true, Instant::now());
            assert_eq!(tracker.trusted(), None, "{id}: cold board locked a class");
            let status = serde_json::to_value(tracker.status()).unwrap();
            assert!(status["candidate"].is_null(), "{id}: cold board voted");
            assert_eq!(status["event"], "waiting_paragon_class", "{id}");
            Some(status)
        } else {
            None
        };
        let war = crate::warplan::replay_evidence(&page);
        let crafting = crate::artisan::replay_sheet(&page);
        let labels = panels
            .as_mut()
            .and_then(|p| crate::artisan::replay_labels(&page, p));
        let expertise = crate::expertise::replay_rows(&page);
        assert!(
            (bullet_rows.is_empty() && marker_rows.is_empty()) || cards.is_some(),
            "{id}: row checks require D4_REAL_OCR"
        );
        let equipment = cards.as_mut().map(|ocr| {
            crate::affix::real_cards::measure(ocr, &pixels, size, &id, &bullet_rows, &marker_rows)
        });
        // A manually assigned page label need not guess an exact clip rect.
        if scene.as_ref().is_some_and(|expected| {
            expected != &observed && observed.split('(').next() != Some(expected.as_str())
        }) {
            errors.push(format!("{id}: expected {scene:?}, got {observed}"));
        }
        if vote.is_some_and(|v| v != format!("{:?}", found.vote)) {
            errors.push(format!("{id}: unexpected class evidence {:?}", found.vote));
        }
        let cpu_bar = reference
            .as_ref()
            .and_then(|_| crate::capture::locate_bar(&pixels, w, h));
        if let Some(ref mut reader) = reference {
            let expected = cpu(reader, &pixels, size);
            if (
                expected.selection,
                expected.disconnect,
                expected.vote,
                cpu_bar,
            ) != (
                found.selection,
                found.disconnect,
                found.vote,
                found.bar_pose,
            ) {
                errors.push(format!(
                    "{id}: CPU {expected:?}, slot bounds {cpu_bar:?}, GPU {found:?}"
                ));
            }
        }
        writeln!(log, "{}", serde_json::json!({
            "id":id, "size":size,"board_start":board_start,"drawn":drawn,"inventory":inventory,"cpu_bar":cpu_bar, "selection":found.selection, "disconnect":found.disconnect,
            "world_map":found.world_map,"whispers":found.whispers, "hud":found.hud, "scores":found.hud_scores,
            "equipment":equipment,"war":war,"crafting":crafting,"craft_labels":labels,"expertise":expertise,"controls":controls,"bar":found.bar_pose, "vote":format!("{:?}",found.vote), "scene":observed, "wall_us":wall
        })).unwrap();
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

// Capture only a newly delivered game client. This test never activates a
// window, sends input, updates the player's settings or submits diagnostics.
#[test]
#[ignore = "manual, foreground game and a new local D4_CLIENT_PNG path required"]
fn foreground_client() {
    use windows::Win32::{
        System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_SINGLETHREADED},
        UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
    };
    let path = PathBuf::from(std::env::var_os("D4_CLIENT_PNG").unwrap());
    assert!(!path.exists());
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED).unwrap() };
    let prev = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut game = GameWindows::default();
    let mut grab = ScreenCapturer::default();
    let mut pixels = Vec::new();
    let t = Instant::now();
    loop {
        assert!(
            t.elapsed() < Duration::from_secs(15),
            "no new foreground game frame"
        );
        std::thread::sleep(Duration::from_millis(30));
        let Some(target) = game.foreground() else {
            continue;
        };
        grab.attach_window(target);
        if matches!(grab.grab(&mut pixels), CaptureStatus::NewFrame)
            && game
                .foreground()
                .is_some_and(|current| current.same_surface(target))
        {
            let size = (grab.width, grab.height);
            let result = grab.evidence();
            eprintln!("{size:?}: {:?} {result:?}", classify(&pixels, size, result));
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            image::write_buffer_with_format(
                &mut fs::File::create_new(&path).unwrap(),
                &pixels,
                size.0 as _,
                size.1 as _,
                image::ExtendedColorType::Rgba8,
                image::ImageFormat::Png,
            )
            .unwrap();
            break;
        }
    }
    drop(grab);
    unsafe {
        SetThreadDpiAwarenessContext(prev);
        RoUninitialize();
    }
}
