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
