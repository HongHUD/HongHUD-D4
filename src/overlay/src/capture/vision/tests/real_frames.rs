//! Opt-in replay through the production entry points. Never transform a frame,
//! infer a label from the detector, or advance a session between unrelated files.
use super::*;
use crate::capture::{whispers, CaptureStatus, GameWindows, ScreenCapturer};
use std::{fs, io::Write, path::PathBuf, time::Duration};

mod activities;
mod class_options;
mod crafting;
mod identity;
mod maps;
mod sequence;
mod talisman;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    id: String,
    path: String,
    // Left, top, width and height measured in the source capture.
    client: [usize; 4],
    scene: Option<String>,
    vote: Option<String>,
    identity: Option<identity::Expected>,
    // Independent single-frame test of the global rail + power-label gate.
    // No inferred pointer, page confirmation, target or OCR completion.
    global_candidate: Option<bool>,
    // Each optional label comes from a reviewed original, never the detector.
    tabs: Option<TabExpectations>,
    step: Option<sequence::Expected>,
    #[serde(default)]
    check_tree: bool,
    #[serde(default)]
    check_paragon: bool,
    // Manually reviewed number of highlighted picker/preview controls, including zero.
    expect_paragon_controls: Option<usize>,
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TabExpectations {
    panel_input: Option<crate::scene::PanelInput>,
    controller_source_left: Option<bool>,
    nav: Option<StripLabel>,
    bag: Option<StripLabel>,
    tree: Option<StripLabel>,
    vendor: Option<StripLabel>,
    equipment_tab: Option<bool>,
    bag_confirmed: Option<bool>,
    bag_selected: Option<u8>,
    skills_panel: Option<bool>,
}

#[derive(Debug, serde::Deserialize)]
enum StripLabel {
    Uncertain,
    #[serde(untagged)]
    Visible(bool),
}

pub(super) fn classify(p: &[u8], (w, h): (usize, usize), evidence: Evidence) -> crate::scene::Scene {
    let mut class = ClassFrame::new(p, w, h).unwrap();
    class.gpu = Some(evidence);
    let frame = crate::paragon::Frame {
        pixels: p,
        width: w,
        height: h,
    };
    crate::scene::classify(&frame, class)
}

// Measure a resident, verified original at its recorded client origin. Each
// iteration is independent. Never feed repetitions to the scene tracker.
fn input_cost(
    gpu: &mut Hardware,
    src: &ID3D11Texture2D,
    origin: (usize, usize),
    pixels: &[u8],
    size: (usize, usize),
    id: &str,
) {
    use std::hint::black_box;
    let frequency = gpu.query(D3D11_QUERY_TIMESTAMP_DISJOINT);
    let start = gpu.query(D3D11_QUERY_TIMESTAMP);
    let end = gpu.query(D3D11_QUERY_TIMESTAMP);
    let mut samples = [const { Vec::new() }; 4];
    let mut last = None;
    let detect = |gpu: &mut Hardware| {
        assert!(gpu.detector.dispatch(&gpu.dev, &gpu.ctx, src, origin, size).unwrap());
    };
    for round in 0..220 {
        unsafe {
            gpu.ctx.Begin(&frequency);
            gpu.ctx.End(&start);
            detect(gpu);
            gpu.ctx.End(&end);
            gpu.ctx.End(&frequency);
        }
        let expected = gpu.detector.read(&gpu.ctx).unwrap();
        let freq: D3D11_QUERY_DATA_TIMESTAMP_DISJOINT = unsafe { gpu.result(&frequency) };
        let a: u64 = unsafe { gpu.result(&start) };
        let b: u64 = unsafe { gpu.result(&end) };
        let t = Instant::now();
        detect(gpu);
        let mut evidence = gpu.detector.read(&gpu.ctx).unwrap();
        let wall = t.elapsed();
        assert_eq!(evidence, expected, "{id}: inconsistent GPU observations");
        let t = Instant::now();
        evidence.refine(black_box(pixels), size);
        let refinement = t.elapsed();
        let scene = classify(pixels, size, evidence);
        let mut class = ClassFrame::new(pixels, size.0, size.1).unwrap();
        class.gpu = Some(evidence);
        let input = crate::scene::PanelInput::detect(scene, class);
        let panel = (scene == crate::scene::Scene::Equipment)
            .then(|| crate::scene::EquipmentPanel::detect(class));
        let observation = black_box((scene, input, panel, evidence.prompts));
        let cpu = t.elapsed();
        if let Some(previous) = last.replace(observation) {
            assert_eq!(observation, previous, "{id}: inconsistent panel observations");
        }
        if round >= 20 && !freq.Disjoint.as_bool() && freq.Frequency > 0 && b >= a {
            samples[0].push((b - a) as f64 * 1e6 / freq.Frequency as f64);
            for (bucket, time) in samples[1..].iter_mut().zip([wall, refinement, cpu]) {
                bucket.push(time.as_secs_f64() * 1e6);
            }
        }
    }
    for (name, values) in ["gpu", "host", "refine", "panel"].into_iter().zip(samples) {
        assert!(!values.is_empty(), "{id}: no valid GPU timestamps");
        stats(&format!("input {id} {name}"), values);
    }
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
    let evidence = gpu.run(&src, size);
    let scene = classify(&pixels, size, evidence);
    assert_eq!(scene, crate::scene::Scene::SkillTree(view));
    let frame = crate::icon_rim::RimFrame { pixels: &pixels, width: size.0, height: size.1 };
    let draw = crate::overlay::real_tree::inspect(&frame, &guide, view, None, None);
    println!("{draw}");
    assert_eq!(draw["locked"], true);
    assert_eq!(draw["control_ink"], serde_json::json!([0]));
    let mut found: Vec<(u32, [bool; 4])> =
        serde_json::from_value(draw["enchant_corners"].clone()).unwrap();
    found.sort_unstable();
    let mut wanted: Vec<_> = expected.into_iter().map(|id| (id, [true; 4])).collect();
    wanted.sort_unstable();
    assert_eq!(found, wanted);
    if let Some(class_path) = std::env::var_os("D4_REAL_CLASS_GUIDE") {
        assert!(fs::read(class_path).unwrap() == fs::read(&guide).unwrap(),
            "tree and slot checks require the same verified selection");
        let mut guide = class_options::load_guide().unwrap();
        let page = crate::paragon::Frame { pixels: &pixels, width: size.0, height: size.1 };
        println!("{}", guide.inspect(&page, scene, evidence, None));
    }
}

// Keep one original texture and one exact-size staging texture. WGC already
// reuses its frame pool; per-file uploads used to grow the driver's deferred
// allocation cache in proportion to the number of pictures in a replay.
struct ReplayTextures {
    original: (usize, usize),
    client: (usize, usize),
    src: ID3D11Texture2D,
    staging: ID3D11Texture2D,
}

impl ReplayTextures {
    fn upload(
        cache: &mut Option<Self>,
        gpu: &mut Hardware,
        pixels: &[u8],
        original: (usize, usize),
        client: (usize, usize),
    ) -> (ID3D11Texture2D, ID3D11Texture2D) {
        if let Some(t) = cache.as_ref() {
            if (t.original, t.client) == (original, client) {
                let pitch = original.0.checked_mul(4).unwrap();
                assert_eq!(Some(pixels.len()), pitch.checked_mul(original.1));
                // SAFETY: the complete original has the matching BGRA stride.
                // The previous iteration's same-frame readback has completed.
                unsafe {
                    gpu.ctx.UpdateSubresource(
                        &t.src, 0, None, pixels.as_ptr().cast(), pitch.try_into().unwrap(), 0,
                    );
                }
                return (t.src.clone(), t.staging.clone());
            }
            if t.client.1 != client.1 {
                // This template scale will be replaced by the next dispatch.
                gpu.detector.layout = None;
            }
            drop(cache.take());
            // Only at a replay surface rebuild, never on a steady frame or on
            // the game's capture thread. Release deferred driver allocations
            // before uploading the next independent original.
            if let Ok(device) = gpu.dev.cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice3>() {
                unsafe {
                    gpu.ctx.ClearState();
                    device.Trim();
                }
            }
        }
        let src = gpu.upload(pixels, original);
        let staging = whispers::texture(
            &gpu.dev,
            client.0 as _,
            client.1 as _,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            D3D11_BIND_FLAG(0),
            None,
        ).unwrap();
        *cache = Some(Self { original, client, src: src.clone(), staging: staging.clone() });
        (src, staging)
    }
}

#[test]
#[ignore = "requires a verified D4_REAL_FRAMES manifest and D3D11 hardware"]
fn replay() {
    let inputs: Vec<Input> =
        serde_json::from_slice(&fs::read(std::env::var_os("D4_REAL_FRAMES").unwrap()).unwrap())
            .unwrap();
    assert!(!inputs.is_empty());
    let mut sequence = sequence::Recording::open(&inputs);
    if inputs.iter().any(|i| i.check_tree) {
        let guide =
            std::env::var_os("D4_REAL_TREE_GUIDE").expect("check_tree requires D4_REAL_TREE_GUIDE");
        assert!(PathBuf::from(guide).is_file(), "missing tree selection");
    }
    let mut log = fs::File::create_new(std::env::var_os("D4_REAL_RESULTS").unwrap()).unwrap();
    let mut gpu = Hardware::new();
    gpu.enable_skill_profile();
    let mut surfaces = None;
    // The regular result schema stays unchanged for the pinned replay checker.
    let mut card_probe = std::env::var_os("D4_REAL_CARD_PROBE")
        .map(|path| fs::File::create_new(path).unwrap());
    gpu.detector.request_cards = card_probe.is_some();
    let mut details = crate::capture::plan::Details::default();
    let mut world = whispers::Detector::new(&gpu.dev).unwrap();
    let mut pixels = crate::capture::ClientBuffer::default();
    let mut errors = Vec::new();
    let mut reference = std::env::var_os("D4_REAL_COMPARE_CPU").map(|_| Reader::default());
    let verify_exit_check = std::env::var_os("D4_REAL_EXIT_CHECK").is_some();
    let mut checked_exits = [0_usize; 4];
    let mut cards = std::env::var_os("D4_REAL_OCR")
        .map(|assets| crate::native_ocr::OcrWorker::start(std::path::Path::new(&assets)).unwrap());
    let mut panels = std::env::var_os("D4_REAL_OCR").map(|assets| {
        crate::native_ocr::OcrWorker::start_paragon(std::path::Path::new(&assets)).unwrap()
    });
    let mut craft_replay = crafting::Replay::open();
    let mut activities = activities::Replay::load();
    let mut class_guide = class_options::load_guide();
    let mut maps = maps::Replay::open();
    let mut hero_reader = std::env::var_os("D4_LOBBY_OCR").map(|assets| {
        crate::native_ocr::OcrWorker::start_paragon(std::path::Path::new(&assets)).unwrap()
    });
    let rune_plan = std::env::var_os("D4_REAL_RUNE_GUIDE").map(|path| {
        let selection: crate::desktop_session::Selection =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let variant = selection.variant;
        let build = selection.build.with_item_power();
        build.validate_selection(variant).unwrap();
        let plan = crate::rune_bag::Plan::new(&build, variant)
            .expect("D4_REAL_RUNE_GUIDE must select a variant with resolved runes");
        (plan, build, variant)
    });
    let check_workers = std::env::var_os("D4_REAL_WORKERS").is_some();
    let wheel_guide = talisman::load_guide();
    let mut skill_ocr = std::env::var_os("D4_REAL_SKILL_OCR").map(|assets| {
        crate::native_ocr::OcrWorker::start_paragon(std::path::Path::new(&assets)).unwrap()
    });
    let assignment_guide = std::env::var_os("D4_REAL_ASSIGNMENT_GUIDE").map(|path| {
        let selection: crate::desktop_session::Selection =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        selection.build.validate_selection(selection.variant).unwrap();
        (selection.build.with_skill_plans(), selection.variant)
    });
    let mut ids = std::collections::HashSet::new();
    for Input {
        id,
        path,
        client: [x, y, w, h],
        scene,
        vote,
        identity,
        global_candidate,
        tabs,
        step,
        check_tree,
        check_paragon,
        expect_paragon_controls,
        tree_lock,
        bullet_rows,
        marker_rows,
    } in inputs
    {
        assert!(check_paragon || expect_paragon_controls.is_none(), "{id}: controls require check_paragon");
        let (p, source) = load_original(std::path::Path::new(&path), [x, y, w, h]);
        assert!(
            ids.insert(id.clone()) && !id.is_empty(),
            "duplicate or empty id {id}"
        );
        assert!(
            w >= 320 && h >= 1080 && w <= source.0 && h <= source.1,
            "{id}: invalid dimensions"
        );
        assert!(
            x <= source.0 - w && y <= source.1 - h,
            "{id}: invalid client"
        );
        let size = (w, h);
        let (src, staging) = ReplayTextures::upload(&mut surfaces, &mut gpu, &p, source, size);
        gpu.skill_previous_lock(sequence.as_ref().is_some_and(|s| s.class_locked()));
        let t = Instant::now();
        let view = gpu
            .detector
            .dispatch_client(&gpu.dev, &gpu.ctx, &src, (x, y), size)
            .unwrap();
        let vision = view.is_some();
        let map = match view {
            Some(view) => world.dispatch_shared(&gpu.ctx, view),
            None => world.dispatch(&gpu.dev, &gpu.ctx, &src, (x, y), size).unwrap(),
        };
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
                pixels.capture(|dst| crate::capture::readback::receive(&gpu.ctx, &staging, size, dst)),
                CaptureStatus::NewFrame
            ));
        }
        let same_client = || {
            pixels.len() == 4 * w * h && pixels.chunks_exact(4 * w).enumerate().all(|(j, row)| {
                let at = ((y + j) * source.0 + x) * 4;
                row == &p[at..at + 4 * w]
            })
        };
        if !crate::capture::has_visual_detail(&pixels) {
            assert!(same_client(), "{id}: changed client bytes");
            if let Some(replay) = &mut maps {
                replay.clear();
            }
            let trace = sequence.as_mut().map(|s| s.interrupt(source));
            writeln!(log, "{}", serde_json::json!({
                "id":id, "size":size, "capture":"InvalidFrame", "sequence":trace
            })).unwrap();
            if scene.is_some() || vote.is_some() || identity.is_some() || global_candidate.is_some()
                || tabs.is_some() || step.is_some() || check_tree || check_paragon || tree_lock.is_some()
                || !bullet_rows.is_empty() || !marker_rows.is_empty()
            {
                errors.push(format!("{id}: uniform client cannot satisfy recognition assertions"));
            }
            continue;
        }
        let primary = vision.then(|| gpu.detector.read(&gpu.ctx).unwrap());
        let seeds = primary.map(|e| e.prompts).unwrap_or_default();
        let bounds = map.then(|| world.bounds(&gpu.ctx, size).unwrap()).flatten();
        let found = Evidence::from_client(primary, &pixels, size, bounds).unwrap();
        let wall = t.elapsed().as_micros();
        let skill_profile = gpu.skill_profile();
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
        assert!(same_client(), "{id}: changed client bytes");
        if std::env::var_os("D4_REAL_INPUT_TIMING").is_some() {
            input_cost(&mut gpu, &src, (x, y), &pixels, size, &id);
        }
        let detected = classify(&pixels, size, found);
        if verify_exit_check {
            // Only withdraw the primary result. Use the complete, byte-checked
            // same-frame client and the independently observed map result.
            use crate::runtime::schedule::{CardPolicy, FrameAccess};
            use crate::scene::{Scene, SceneTracker};
            let degraded = Evidence::from_client(None, &pixels, size, found.whispers).unwrap();
            assert!(degraded.exit_check_only);
            let exit = classify(&pixels, size, degraded);
            let wanted = match detected {
                Scene::Disconnected | Scene::CharacterSelection => detected,
                _ if found.world_map => Scene::WorldMap,
                _ => Scene::Unknown,
            };
            assert_eq!(exit, wanted, "{id}: degraded session exit or map");
            let mut one = SceneTracker::default();
            let input = crate::capture::Pixels::Client.input(&pixels, size, &[]).unwrap();
            assert_eq!(one.observe_input(&input, degraded).0, exit);
            let access = FrameAccess::new(&one, true, false);
            assert_eq!(one.awaiting_game(), exit.ends_character(), "{id}");
            assert_eq!(access.card_policy(), CardPolicy::Skip, "{id}");
            assert_eq!(access.show, exit == Scene::WorldMap, "{id}");
            assert!(!access.can_craft(crate::runtime::WorkMode::Idle, false), "{id}");
            checked_exits[match exit {
                Scene::CharacterSelection => 0,
                Scene::Disconnected => 1,
                Scene::WorldMap => 2,
                _ => 3,
            }] += 1;
        }
        // Only a recording provides a predecessor. Keep the full read above
        // as the byte and classification reference, never as a second vote.
        use crate::capture::Pixels;
        let demand = sequence.as_ref().map_or(Pixels::Client, |s| s.demand(found));
        let region = (demand == Pixels::Details).then(|| {
            assert!(details.read(&gpu.dev, &gpu.ctx, &src, (x, y), size));
            let page = pixels.view(w, h);
            let rect = crate::hero_select::region(&page).unwrap();
            assert_eq!(crate::panel_text::copy(&page, rect), details.bytes, "{id}: region");
            details.bytes.as_slice()
        });
        let mut global_bounds = [None; 2];
        let global = (global_candidate.is_some() || card_probe.is_some() || std::env::var_os("D4_REAL_GLOBAL").is_some()).then(|| {
            let evidence = found.global_card;
            let start = Instant::now();
            let found = crate::affix_card::CardLocator::default().find_global(&pixels, size, -1);
            let elapsed = start.elapsed().as_micros();
            if let Some(sidecar) = card_probe.as_mut() {
                assert_ne!(evidence, CardEvidence::Unavailable, "{id}: missing GPU card result");
                if std::env::var_os("D4_REAL_CARD_VERIFY").is_some() {
                    gpu.detector.card_probe.as_ref().unwrap().verify_samples(
                        &gpu.dev, &gpu.ctx, &pixels, size, &id,
                    );
                }
                assert!(found.is_none() || evidence == CardEvidence::Possible, "{id}: GPU rejected card");
                writeln!(sidecar, "{}", serde_json::json!({"id":id, "probe":evidence,
                    "global":found.is_some(), "observed":format!("{detected:?}"), "cpu_us":elapsed,
                    "pixels":demand, "bgra":match demand {
                        Pixels::Client => pixels.len(), Pixels::Details => region.unwrap().len(),
                        Pixels::EvidenceOnly => 0,
                    }})).unwrap();
            }
            if let Some(card) = &found {
                global_bounds = [Some(card.hovered), card.equipped];
            }
            let rect = |r: crate::matcher::RectI| [r.x, r.y, r.w, r.h];
            serde_json::json!({"candidate":found.is_some(),"us":elapsed,
                "bounds":found.map(|c| [Some(rect(c.hovered)), c.equipped.map(rect)])})
        });
        if let Some(expected) = global_candidate {
            let candidate = global.as_ref().unwrap()["candidate"].as_bool().unwrap();
            if candidate != expected {
                errors.push(format!("{id}: expected global candidate {expected}, got {candidate}"));
            }
        }
        let observed = format!("{detected:?}");
        let mut f = ClassFrame::new(&pixels, w, h).unwrap();
        f.gpu = Some(found);
        let mut inventory = serde_json::json!({"bag":f.equipment_visible(),"stash":f.stash_visible(),
            "gear":f.gear_column_visible(),"tabs":f.character_panel_visible(),"sockets":f.socketables_visible() && f.has_bag_art()});
        assert!(
            check_tree || tree_lock.is_none(),
            "{id}: tree_lock requires check_tree"
        );
        let drawn = check_tree.then(|| {
            // Panel replays need an explicit human page label. Existing
            // unlabelled check_tree requests still require a fullscreen tree.
            let (view, protected) = if scene.as_deref() == Some("SkillTree(Panel)") {
                (crate::matcher::ViewKind::Panel, 1)
            } else {
                (crate::matcher::ViewKind::Fullscreen, 5)
            };
            assert_eq!(detected, crate::scene::Scene::SkillTree(view), "{id}");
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
                view,
                found.bar_pose,
                skill_ocr.as_mut(),
            );
            if check_workers {
                crate::overlay::real_tree::check_worker(&pixels.view(w, h), &guide, view, found.bar_pose, &draw);
            }
            let expected_lock = tree_lock.unwrap_or(true);
            if draw["locked"] != expected_lock
                || draw["control_ink"]
                    .as_array()
                    .is_none_or(|c| c.len() != protected || c.iter().any(|n| n != 0))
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
        let page = pixels.view(w, h);
        // Discover existing cards in unlabelled material without installing
        // a guide, inferring a class or treating detection as ground truth.
        let detail_candidate = skill_ocr.as_mut()
            .filter(|_| !check_tree && matches!(detected, crate::scene::Scene::SkillTree(_)))
            .map(|ocr| crate::skill_progress::contribution::inspect(ocr, &page, None).1);
        let panel_input = crate::scene::PanelInput::detect(detected, f);
        let wheel = matches!(detected, crate::scene::Scene::Talisman)
            .then(|| talisman::inspect(&page, found, panel_input, wheel_guide.as_ref()));
        // Each static observation is independent. The supplied guide fixes
        // the previously verified class, never the scene or the actual slots.
        let assignment = assignment_guide.as_ref().map(|(build, index)| {
            crate::skill_progress::assignment::Reader::default().inspect(
                &page, build, *index, Some(&build.class_name), found.bar_pose,
            )
        });
        let hero = if found.selection {
            hero_reader.as_mut().and_then(|reader| {
                let rect = crate::hero_select::region(&page)?;
                let pixels = crate::panel_text::copy(&page, rect);
                let response = reader.read_crop(rect, h, &pixels, false).unwrap()?;
                crate::hero_select::parse(&response.lines, rect)
            })
        } else { None };
        // A single-frame inspection of the same reader used by the equipment
        // page. No invented scene confirmation, cursor or display submission.
        if let Some((plan, build, variant)) = &rune_plan {
            let panel = (detected == crate::scene::Scene::Equipment)
                .then(|| crate::scene::EquipmentPanel::detect(f));
            inventory["panel"] = serde_json::json!(panel.map(|p| format!("{p:?}")));
            inventory["close"] = serde_json::json!(f.mouse_close_visible());
            inventory["activity"] = serde_json::json!(f.activity_panel_visible());
            let now = Instant::now();
            let matches = plan.read_with_evidence(&page, Some(found));
            inventory["rune_us"] = serde_json::json!(now.elapsed().as_micros());
            let boxes: Vec<_> = matches.into_iter()
                .flat_map(|m| m.boxes(w as i32, h as i32))
                .map(|r| [r.x, r.y, r.w, r.h])
                .collect();
            inventory["rune_boxes"] = serde_json::json!(boxes);
            inventory["rune_ink"] = serde_json::json!(matches.map(|m| {
                assert!(panel.is_some(), "{id}: grid outside the equipment panel");
                crate::overlay::Direct2DOverlay::inspect_rune_paint(build, *variant, &page, m)
            }).unwrap_or_default());
        }
        let trace = sequence.as_mut().map(|s| {
            let input = demand.input(&pixels, size, region.unwrap_or_default()).unwrap();
            s.observe(detected, found, &input, source, step, &mut errors)
        });
        let map_detail = maps.as_mut().map(|replay| {
            replay.inspect(&id, &page, f, detected, sequence.as_ref(), global_bounds)
        });
        let identity = identity::inspect(&id, &page, detected, f, identity, &mut errors);
        if check_workers && check_tree {
            let class = crate::character_class::PanelMatch::worker_once(&page, detected);
            assert_eq!(serde_json::json!(class), identity["tree"], "{id}: asynchronous class");
        }
        let controller_source_left = match (detected, panel_input) {
            (crate::scene::Scene::Equipment | crate::scene::Scene::Talisman, crate::scene::PanelInput::Xbox) =>
                f.controller_card_source_left(),
            _ => None,
        };
        let input_tabs = serde_json::json!({
            "panel_input": panel_input,
            "controller_source_left": controller_source_left,
            "equipment_tab":page.equipment_tab(found.prompts.nav).is_some(),
            "class_tab":f.class_tab().map(|c| c.id()),
            "selected_mechanic":f.selected_mechanic().map(|c| c.id()),
            "bag_shift":found.bag.map(|t| t.shift),"bag_scores":f.bag_scores(),
            "bag_selected":found.bag.and_then(|t| t.selected),
            "bag_confirmed":f.has_bag_art(),
            "skills_panel":matches!(page.tree_tab_at(false, found.prompts.tree),
                Some(crate::paragon::CharacterTab::Skills(_))),
        });
        if let Some(tabs) = tabs {
            use crate::capture::prompts::Strip;
            if let Some(expected) = tabs.panel_input {
                if panel_input != expected {
                    errors.push(format!("{id}: panel input expected {expected:?}, got {panel_input:?}"));
                }
            }
            let prompts = found.prompts;
            for (name, label, strip) in [
                ("nav", tabs.nav, prompts.nav),
                ("bag", tabs.bag, prompts.bag),
                ("tree", tabs.tree, prompts.tree),
                ("vendor", tabs.vendor, prompts.vendor),
            ] {
                if let Some(expected) = label {
                    if !matches!((&expected, strip),
                        (StripLabel::Uncertain, Strip::Uncertain)
                        | (StripLabel::Visible(true), Strip::Xbox(_))
                        | (StripLabel::Visible(false), Strip::Absent)) {
                        errors.push(format!("{id}: {name} Xbox pair expected {expected:?}, got {strip:?}"));
                    }
                }
            }
            if let Some(want) = tabs.bag_selected {
                assert!((1..=5).contains(&want));
                if input_tabs["bag_selected"] != want {
                    errors.push(format!("{id}: selected icon expected {want}, got {}", input_tabs["bag_selected"]));
                }
            }
            for (name, label) in [
                ("controller_source_left", tabs.controller_source_left),
                ("equipment_tab", tabs.equipment_tab),
                ("bag_confirmed", tabs.bag_confirmed),
                ("skills_panel", tabs.skills_panel),
            ] {
                if let Some(expected) = label {
                    if input_tabs[name] != expected {
                        errors.push(format!("{id}: {name} expected {expected}, got {}", input_tabs[name]));
                    }
                }
            }
        }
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
        let board_draw = check_paragon.then(|| {
            let crate::scene::Scene::Paragon(field) = detected else {
                panic!("{id}: expected a board")
            };
            let guide = PathBuf::from(
                std::env::var_os("D4_REAL_PARAGON_GUIDE")
                    .expect("check_paragon requires D4_REAL_PARAGON_GUIDE"),
            );
            let draw = crate::overlay::real_paragon::inspect(&page, field, &guide, &id);
            if let Some(expected) = expect_paragon_controls {
                let count = draw["controls"].as_array().map_or(0, Vec::len);
                assert_eq!(count, expected, "{id}: highlighted paragon controls");
            }
            draw
        });
        let war = crate::warplan::replay_evidence(&page);
        let activity = activities.as_mut().map(|a| {
            a.inspect(&id, &page, detected, found, sequence.as_ref())
        });
        let crafting = crate::artisan::replay_sheet(&page);
        let (labels, craft_detail) = crafting::inspect(
            &page, f, detected, panels.as_mut(), craft_replay.as_mut(), sequence.as_ref(),
        );
        let expertise = crate::expertise::replay_rows(&page);
        let class_options = class_guide.as_mut().map(|guide| {
            guide.inspect(&page, detected, found, sequence.as_ref())
        });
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
            "wheel":wheel, "assignment":assignment, "detail_candidate":detail_candidate,
            "global":global, "identity":identity, "skill_profile":skill_profile,
            "hero":hero,"sequence":trace,"prompt_seeds":seeds, "prompts":found.prompts, "input_tabs":input_tabs, "id":id, "size":size,"board_start":board_start,"board_draw":board_draw,"drawn":drawn,"inventory":inventory,"cpu_bar":cpu_bar, "selection":found.selection, "disconnect":found.disconnect,
            "world_map":found.world_map,"whispers":found.whispers, "hud":found.hud, "scores":found.hud_scores,
            "activity":activity, "class_options":class_options, "craft_detail":craft_detail,
            "map_detail":map_detail,
            "equipment":equipment,"war":war,"crafting":crafting,"craft_labels":labels,"expertise":expertise,"controls":controls,"bar":found.bar_pose, "vote":format!("{:?}",found.vote), "scene":observed, "wall_us":wall
        })).unwrap();
    }
    if verify_exit_check {
        eprintln!("Primary unavailable (selection, disconnect, map, withheld): {checked_exits:?}");
    }
    // A replay may end before the next periodic telemetry window.
    if let Some(replay) = maps { replay.finish(); }
    crate::telemetry::flush();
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
    let mut pixels = crate::capture::ClientBuffer::default();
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
        assert!(target.supports_guidance(), "game client below 1080p");
        grab.attach_window(target);
        if matches!(grab.grab(&mut pixels), CaptureStatus::NewFrame)
            && game
                .foreground()
                .is_some_and(|current| current.same_surface(target))
        {
            let size = (grab.width, grab.height);
            let result = grab.evidence();
            eprintln!("{size:?}: {:?} {result:?}", classify(&pixels, size, result));
            let mut pixels = pixels.to_vec();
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
