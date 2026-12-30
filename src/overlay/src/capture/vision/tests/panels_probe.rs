//! Opt-in A/B of independently verified originals, never an input sequence.
use super::*;
use crate::{
    capture::panels,
    desktop_session::Selection,
    matcher::SkillTreeMatcher,
    paragon::{Frame, ParagonGuide},
    scene::Scene,
    warplan,
};
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

#[derive(serde::Deserialize)]
struct Case {
    id: String,
    path: PathBuf,
    client: [usize; 4],
    guide: PathBuf,
    scene: Option<String>,
    check_tree: Option<bool>,
    tree_lock: Option<bool>,
}

fn plans(path: &Path) -> Vec<Selection> {
    let mut files = if path.is_dir() {
        fs::read_dir(path)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|a| a == "json"))
            .collect()
    } else {
        vec![path.to_path_buf()]
    };
    files.sort();
    assert!(!files.is_empty());
    files
        .into_iter()
        .map(|file| {
            let s: Selection = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
            s.build.validate_selection(s.variant).unwrap();
            s
        })
        .collect()
}

fn board(
    frame: &Frame<'_>,
    field: crate::paragon::Field,
    guide: &Selection,
    evidence: Option<&panels::Evidence>,
) -> crate::paragon::ParagonView {
    let mut g = ParagonGuide::new(Path::new("../../data"));
    let build = Arc::new(guide.build.clone().with_skill_plans());
    g.enable_background(build.clone(), guide.variant).unwrap();
    let start = Instant::now();
    let mut view = g.update_with_gpu(
        frame,
        field,
        &build,
        &build.variants[guide.variant],
        true,
        (-1., -1.),
        false,
        evidence,
    );
    for _ in 0..2 {
        if !view.controls.is_empty() {
            break;
        }
        loop {
            g.poll_background();
            if g.needs_update() {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        view = g.update_with_gpu(
            frame,
            field,
            &build,
            &build.variants[guide.variant],
            true,
            (-1., -1.),
            false,
            None,
        );
        if !g.pending_picker_title() {
            break;
        }
    }
    view
}

#[test]
#[ignore = "requires reviewed originals with client coordinates, matching guide files and hardware D3D11"]
fn compare() {
    let env = |key| PathBuf::from(std::env::var_os(key).unwrap());
    let inputs: Vec<Case> =
        serde_json::from_slice(&fs::read(env("D4_GPU_PANEL_INPUTS")).unwrap()).unwrap();
    assert!(!inputs.is_empty());
    let mut seen = std::collections::HashSet::new();
    let mut log = fs::File::create_new(env("D4_GPU_PANEL_RESULTS")).unwrap();
    let mut gpu = Hardware::new();
    let dxgi: windows::Win32::Graphics::Dxgi::IDXGIDevice = gpu.dev.cast().unwrap();
    let desc = unsafe { dxgi.GetAdapter().unwrap().GetDesc().unwrap() };
    eprintln!(
        "D3D11 adapter {}",
        String::from_utf16_lossy(&desc.Description).trim_end_matches('\0')
    );
    let passes = std::env::var("D4_GPU_PANEL_SAMPLES")
        .ok()
        .map_or(0, |s| s.parse::<usize>().unwrap());
    let assets = Path::new("../../data/assets");
    let mut failed = Vec::new();
    for case in inputs {
        let id = case.id;
        assert!(seen.insert(id.clone()) && !id.is_empty());
        let (p, raw) = load_original(&case.path, case.client);
        let [x, y, w, h] = case.client;
        let size = (w, h);
        let tex = gpu.upload(&p, raw);
        let mut pixels = Vec::new();
        let staging = crate::capture::whispers::texture(
            &gpu.dev,
            w as u32,
            h as u32,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            D3D11_BIND_FLAG(0),
            None,
        )
        .unwrap();
        let mut run = |gpu: &mut Hardware,
                       scene: Scene,
                       matcher: Option<&SkillTreeMatcher>,
                       trace: bool| {
            gpu.detector.panels.request(scene, matcher);
            let queries = trace.then(|| {
                (
                    gpu.query(D3D11_QUERY_TIMESTAMP_DISJOINT),
                    gpu.query(D3D11_QUERY_TIMESTAMP),
                    gpu.query(D3D11_QUERY_TIMESTAMP),
                )
            });
            let t = Instant::now();
            if let Some((freq, a, _)) = &queries {
                unsafe {
                    gpu.ctx.Begin(freq);
                    gpu.ctx.End(a);
                }
            }
            assert!(gpu
                .detector
                .dispatch(&gpu.dev, &gpu.ctx, &tex, (x, y), size)
                .unwrap());
            if let Some((freq, _, b)) = &queries {
                unsafe {
                    gpu.ctx.End(b);
                    gpu.ctx.End(freq);
                }
            }
            unsafe {
                crate::capture::readback::copy_client(&gpu.ctx, &tex, &staging, raw, (x, y), size);
                assert!(matches!(
                    crate::capture::readback::receive(&gpu.ctx, &staging, size, &mut pixels),
                    crate::capture::CaptureStatus::NewFrame
                ));
            }
            let mut sample = gpu.detector.read(&gpu.ctx).unwrap();
            let wall = t.elapsed().as_micros();
            let micros = queries.and_then(|(freq, a, b)| unsafe {
                let info: D3D11_QUERY_DATA_TIMESTAMP_DISJOINT = gpu.result(&freq);
                let start: u64 = gpu.result(&a);
                let stop: u64 = gpu.result(&b);
                (!info.Disjoint.as_bool() && stop >= start && info.Frequency > 0)
                    .then(|| (stop - start) as f64 * 1e6 / info.Frequency as f64)
            });
            sample.refine(&pixels, size);
            (sample, wall, micros)
        };
        let (base, _, _) = run(&mut gpu, Scene::Unknown, None, false);
        assert!(gpu.detector.panels.evidence().is_none());
        let client: Vec<_> = p
            .chunks_exact(raw.0 * 4)
            .skip(y)
            .take(h)
            .flat_map(|r| r[x * 4..(x + w) * 4].iter().copied())
            .collect();
        let frame = Frame {
            pixels: &client,
            width: w,
            height: h,
        };
        let mut class = ClassFrame::new(&client, w, h).unwrap();
        class.gpu = Some(base);
        let scene = crate::scene::classify(&frame, class);
        let observed = format!("{scene:?}");
        if let Some(label) = case.scene {
            assert!(
                observed == label || observed.split('(').next() == Some(&label),
                "{id} {scene:?}"
            );
        } else if case.check_tree == Some(true) {
            // Keep the historical replay contract for unlabelled check_tree.
            assert_eq!(
                scene,
                Scene::SkillTree(crate::matcher::ViewKind::Fullscreen)
            );
        } else {
            panic!("{id}: missing reviewed scene");
        }
        let plans = plans(&case.guide);
        if scene != Scene::Warplan {
            assert_eq!(plans.len(), 1, "{id}: ambiguous selection");
        }
        let matcher = if let Scene::SkillTree(view) = scene {
            assert_eq!(case.check_tree, Some(true));
            let mut matcher = SkillTreeMatcher::for_build(assets, assets, &plans[0].build).unwrap();
            matcher.set_skill_view(Some(view), true);
            Some(matcher)
        } else {
            None
        };
        let (sample, cold, _) = run(&mut gpu, scene, matcher.as_ref(), false);
        assert_eq!(base, sample, "{id}: non-panel evidence");
        let evidence = gpu
            .detector
            .panels
            .evidence()
            .unwrap_or_else(|| panic!("{id}: no panel response, {scene:?}"));
        let elapsed = Instant::now();
        let (description, cpu_us, gpu_finish_us) = match scene {
            Scene::SkillTree(_) => {
                let matcher = matcher.as_ref().unwrap();
                let peaks = evidence.hubs(size).unwrap();
                let cpu = matcher
                    .search_copy()
                    .acquire_bgra(&client, w, h, (-1., -1.));
                let cpu_us = elapsed.elapsed().as_micros();
                let start = Instant::now();
                let offloaded = matcher.search_copy().acquire_until_cancelled(
                    &client,
                    w,
                    h,
                    (-1., -1.),
                    Some(peaks),
                    || false,
                );
                let finish = start.elapsed().as_micros();
                let pose = |q: crate::matcher::MatchResult| {
                    (q.locked, q.scale, q.tx, q.ty, q.clip_rect, q.view, q.mode)
                };
                if pose(cpu) != pose(offloaded) {
                    failed.push(id.clone());
                }
                assert_eq!(
                    cpu.locked,
                    case.tree_lock.unwrap_or(true),
                    "{id}: source lock"
                );
                (
                    json!({
                        "cpu":format!("{:?}",pose(cpu)), "gpu":format!("{:?}",pose(offloaded)),
                        "locked":cpu.locked, "tests":peaks.scores.len(),
                        "positive":peaks.scores.iter().filter(|(score,_)|*score>=0.42).count()
                    }),
                    cpu_us,
                    finish,
                )
            }
            Scene::Paragon(field) => {
                let profile = evidence.projection(size, field).unwrap();
                frame.time_projection(field, None);
                let cpu_us = elapsed.elapsed().as_micros();
                let start = Instant::now();
                frame.time_projection(field, Some(profile));
                let finish = start.elapsed().as_micros();
                let shape = frame.validate_projection(field, profile);
                let cpu = board(&frame, field, &plans[0], None);
                let active = board(&frame, field, &plans[0], Some(evidence));
                assert!(cpu == active, "{id}: changed paragon result");
                (
                    json!({
                        "projection":shape, "marks":active.marks.len(),
                        "controls":active.controls.len(), "instruction":active.instruction
                    }),
                    cpu_us,
                    finish,
                )
            }
            Scene::Warplan => {
                let (available, cpu_us) = warplan::check_gpu_anchors(&frame, evidence);
                let mut marks = 0;
                let mut searches = 0;
                for s in &plans {
                    let v = &s.build.variants[s.variant];
                    let mut scalar = warplan::AnchorSearch::new(None);
                    let mut probe = warplan::AnchorSearch::new(Some(evidence));
                    let cpu = warplan::read_with_gpu(&frame, &s.build, v, &mut scalar);
                    let active = warplan::read_with_gpu(&frame, &s.build, v, &mut probe);
                    assert_eq!(active, cpu, "{id}: changed warplan result");
                    assert_eq!(probe.requested, scalar.requested, "{id}: changed demand");
                    searches += usize::from(probe.requested);
                    marks += active.marks.len();
                }
                (
                    json!({
                        "anchors":available, "searches":searches, "plans":plans.len(), "marks":marks
                    }),
                    cpu_us,
                    0,
                )
            }
            _ => panic!("{id}: unrelated scene {scene:?}"),
        };
        gpu.detector.panels.request(Scene::Unknown, None);
        assert!(
            gpu.detector.panels.evidence().is_none(),
            "{id}: stale panel result"
        );
        let mut timing = Vec::new();
        if passes > 0 {
            for turn in 0..(passes + 5) * 2 {
                let enabled = matches!(turn % 4, 0 | 3);
                let target = if enabled { scene } else { Scene::Unknown };
                let (sample, wall, us) = run(&mut gpu, target, matcher.as_ref(), true);
                assert_eq!(base, sample, "{id}");
                assert_eq!(
                    enabled,
                    gpu.detector.panels.evidence().is_some(),
                    "{id}: leaked evidence"
                );
                if turn >= 10 {
                    timing.push((enabled, wall, us));
                }
            }
        }
        assert_eq!(client, pixels, "{id}: readback changed");
        let row = json!({
            "id":id, "size":size, "scene":observed, "probe":description,
            "first_us":cold, "cpu_us":cpu_us, "finish_us":gpu_finish_us, "timing":timing
        });
        writeln!(log, "{row}").unwrap();
    }
    assert!(failed.is_empty(), "changed skill poses {failed:?}");
}
