//! Compare readback and global-card work on one unchanged source at a time.
//! This never feeds independent observations to a tracker or schedules OCR.
use super::*;
use crate::{affix_card::CardLocator, capture::plan::Details, scene::Scene};

#[derive(serde::Deserialize)]
struct Case {
    id: String,
    path: std::path::PathBuf,
    client: [usize; 4],
}

fn exit_read(
    gpu: &mut Hardware,
    frame: &Surface,
    details: &mut Details,
    scene: Scene,
) -> (u128, usize) {
    let start = Instant::now();
    assert!(gpu
        .detector
        .dispatch(&gpu.dev, &gpu.ctx, &frame.src, frame.origin, frame.size)
        .unwrap());
    let evidence = gpu.detector.read(&gpu.ctx).unwrap();
    if evidence.disconnect {
        assert_eq!(scene, Scene::Disconnected);
        return (start.elapsed().as_nanos(), 0);
    }
    assert!(evidence.selection && scene == Scene::CharacterSelection);
    assert!(details.read(&gpu.dev, &gpu.ctx, &frame.src, frame.origin, frame.size));
    let ns = start.elapsed().as_nanos();
    let client = crate::paragon::Frame {
        pixels: &frame.out,
        width: frame.size.0,
        height: frame.size.1,
    };
    let rect = crate::hero_select::region(&client).unwrap();
    assert_eq!(crate::panel_text::copy(&client, rect), details.bytes);
    (ns, details.bytes.len())
}

#[test]
#[ignore = "requires D3D11 and a verified original manifest with measured client areas"]
fn shared_client_view() {
    let cases: Vec<Case> = serde_json::from_slice(
        &fs::read(env::var_os("D4_REAL_FRAMES").unwrap()).unwrap(),
    ).unwrap();
    assert!(!cases.is_empty());
    let mut log = std::io::BufWriter::new(fs::File::create_new(
        env::var_os("D4_PIPELINE_RESULTS").unwrap(),
    ).unwrap());
    let mut ids = std::collections::HashSet::new();
    let mut gpu = Hardware::new();
    // Switching from a copied strip to a shared SRV releases the strip in
    // production. Keep separate detectors so A never pays for B's cleanup.
    let mut world = [whispers::Detector::new(&gpu.dev).unwrap(), whispers::Detector::new(&gpu.dev).unwrap()];
    let clock = enabled("D4_PIPELINE_GPU_TIMING").then(|| Clocks::new(&gpu));
    let control = enabled("D4_PIPELINE_CONTROL");
    for Case { id, path, client } in cases {
        assert!(!id.is_empty() && ids.insert(id.clone()));
        let (pixels, original) = load_original(&path, client);
        let mut reference = None;
        for direct in [true, false] {
            let mut frame = Surface::new(&gpu, &pixels, original, client, direct);
            // Independent resident-input measurements, not new scene votes.
            for i in 0..32 {
                let arm = matches!(i % 8, 1 | 2 | 4 | 7);
                let shared = arm && !control;
                let (evidence, host) = measure_view(
                    &mut gpu, &mut world[usize::from(arm)], &mut frame, clock.as_ref(), false, shared,
                );
                assert!(frame.matches(&pixels, &frame.out), "{id}: client bytes");
                assert_eq!(evidence, *reference.get_or_insert(evidence), "{id}: evidence");
                if i >= 8 {
                    writeln!(log, "{}", serde_json::json!({
                        "id":id, "index":i-8, "direct":direct, "arm":arm,
                        "shared":shared, "timing":host, "world_map":evidence.world_map,
                    })).unwrap();
                }
            }
        }
    }
    log.flush().unwrap();
}

#[test]
#[ignore = "requires D3D11 and a verified original manifest with measured client areas"]
fn compare() {
    let cases: Vec<Case> =
        serde_json::from_slice(&fs::read(env::var_os("D4_REAL_FRAMES").unwrap()).unwrap()).unwrap();
    assert!(!cases.is_empty());
    let mut ids = std::collections::HashSet::new();
    let file = fs::File::create_new(env::var_os("D4_PIPELINE_RESULTS").unwrap()).unwrap();
    let mut log = std::io::BufWriter::new(file);
    let mut gpu = Hardware::new();
    let mut world = whispers::Detector::new(&gpu.dev).unwrap();
    let mut details = Details::default();
    let mut locator = CardLocator::default();
    let control = enabled("D4_PIPELINE_CONTROL");
    for Case { id, path, client } in cases {
        assert!(!id.is_empty() && ids.insert(id.clone()));
        let (pixels, original) = load_original(&path, client);
        for direct in [true, false] {
            let mut frame = Surface::new(&gpu, &pixels, original, client, direct);
            gpu.detector.request_cards = false;
            let (reference, _) = measure(&mut gpu, &mut world, &mut frame, None, false);
            assert!(frame.matches(&pixels, &frame.out));
            let scene = super::super::real_frames::classify(&frame.out, frame.size, reference);
            let exit = scene.ends_character();
            let bounds = |cards: crate::affix_card::LocatedCards| (cards.hovered, cards.equipped);
            let expected = (!exit)
                .then(|| locator.find_global(&frame.out, frame.size, -1).map(bounds))
                .flatten();
            // Two warmups and twelve samples per arm. Repeat the same path
            // for a control comparison, including the same client copy.
            for i in 0..28 {
                let arm = matches!(i % 8, 1 | 2 | 4 | 7);
                let optimized = arm && !control;
                gpu.detector.request_cards = optimized && !exit;
                let mut probe = CardEvidence::Unavailable;
                let (ns, bytes) = if optimized && exit {
                    exit_read(&mut gpu, &frame, &mut details, scene)
                } else {
                    let (mut evidence, host) =
                        measure(&mut gpu, &mut world, &mut frame, None, false);
                    probe = std::mem::take(&mut evidence.global_card);
                    assert_eq!(evidence, reference, "{id}: changed primary evidence");
                    assert_eq!(
                        probe != CardEvidence::Unavailable,
                        gpu.detector.request_cards
                    );
                    let scan = Instant::now();
                    let found = if !exit && probe != CardEvidence::Absent {
                        locator.find_global(&frame.out, frame.size, -1).map(bounds)
                    } else {
                        None
                    };
                    let scan_ns = scan.elapsed().as_nanos();
                    assert_eq!(found, expected, "{id}: global bounds");
                    assert!(frame.matches(&pixels, &frame.out));
                    (
                        host["total_ns"].as_u64().unwrap() as u128 + scan_ns,
                        frame.out.len(),
                    )
                };
                if i >= 4 {
                    writeln!(log, "{}", serde_json::json!({
                        "id":id,"srv":direct,"arm_b":arm,"control":control,"index":i-4,
                        "scene":format!("{scene:?}"),"probe":probe,"candidate":expected.is_some(),
                        "host_ns":ns,"bytes":bytes,
                    })).unwrap();
                }
            }
        }
    }
    log.flush().unwrap();
}

#[test]
#[ignore = "requires D3D11 and a verified original manifest with measured client areas"]
fn card_clock() {
    // One original at a time. Timed dispatches do not feed any tracker.
    // Read all four stamps only after the same-frame evidence is complete.
    let cases: Vec<Case> =
        serde_json::from_slice(&fs::read(env::var_os("D4_REAL_FRAMES").unwrap()).unwrap()).unwrap();
    assert!(!cases.is_empty());
    let mut seen = std::collections::HashSet::new();
    let file = fs::File::create_new(env::var_os("D4_PIPELINE_RESULTS").unwrap()).unwrap();
    let mut log = std::io::BufWriter::new(file);
    let mut gpu = Hardware::new();
    let mut world = whispers::Detector::new(&gpu.dev).unwrap();
    let clock = Clocks::new(&gpu);
    let mut locator = CardLocator::default();
    for Case { id, path, client } in cases {
        assert!(!id.is_empty() && seen.insert(id.clone()));
        let (pixels, original) = load_original(&path, client);
        for direct in [true, false] {
            let mut frame = Surface::new(&gpu, &pixels, original, client, direct);
            gpu.detector.request_cards = false;
            let (reference, _) = measure(&mut gpu, &mut world, &mut frame, None, false);
            assert!(frame.matches(&pixels, &frame.out));
            let global = locator.find_global(&frame.out, frame.size, -1).is_some();
            gpu.detector.request_cards = true;
            let (mut check, _) = measure(&mut gpu, &mut world, &mut frame, None, false);
            let probe = std::mem::take(&mut check.global_card);
            assert_eq!(check, reference);
            assert_ne!(probe, CardEvidence::Unavailable);
            assert!(!global || probe == CardEvidence::Possible);
            gpu.detector.card_probe.as_mut().unwrap().clock = Some(clock.stamps.clone());
            let mut prior = None;
            for i in 0..22 {
                unsafe {
                    gpu.ctx.Begin(&clock.period);
                }
                assert!(gpu
                    .detector
                    .dispatch(&gpu.dev, &gpu.ctx, &frame.src, frame.origin, frame.size)
                    .unwrap());
                unsafe {
                    gpu.ctx.End(&clock.period);
                }
                let found = gpu.detector.read(&gpu.ctx).unwrap();
                assert_eq!(found.global_card, probe);
                assert_eq!(found, *prior.get_or_insert(found));
                let f: D3D11_QUERY_DATA_TIMESTAMP_DISJOINT = unsafe { gpu.result(&clock.period) };
                let t: [u64; 4] = clock.stamps.each_ref().map(|q| unsafe { gpu.result(q) });
                assert!(!f.Disjoint.as_bool() && f.Frequency > 0 && t.is_sorted());
                if i >= 2 {
                    let ns = |a: usize, b: usize| (t[b] - t[a]) as f64 * 1e9 / f.Frequency as f64;
                    writeln!(log, "{}", serde_json::json!({"id":id,"direct":direct,"i":i-2,"probe":probe,"global":global,"stage_ns":[ns(0,1),ns(1,2),ns(2,3),ns(0,3)]})).unwrap();
                }
            }
        }
        // Independent images are not a real capture sequence. Reclaim
        // deferred allocations between test cases, outside all timestamps.
        use windows::Win32::Graphics::Dxgi::IDXGIDevice3;
        if let Ok(device) = gpu.dev.cast::<IDXGIDevice3>() {
            unsafe {
                gpu.ctx.ClearState();
                device.Trim();
            }
        }
    }
    log.flush().unwrap();
}
