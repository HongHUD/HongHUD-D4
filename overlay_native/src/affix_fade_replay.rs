use super::*;

fn img(file: &str) -> Vec<u8> {
    let mut im = image::open(Path::new("tests/fixtures/equipment").join(file))
        .unwrap()
        .into_rgba8();
    assert_eq!(im.dimensions(), (2560, 1440));
    for p in im.pixels_mut() {
        p.0.swap(0, 2);
    }
    im.into_raw()
}

fn fade(image: &[u8], base: &[u8], percent: u16) -> Vec<u8> {
    image
        .iter()
        .zip(base)
        .map(|(&v, &b)| ((u16::from(v) * percent + (100 - percent) * u16::from(b)) / 100) as u8)
        .collect()
}

const SIZE: (usize, usize) = (2560, 1440);

#[test]
fn uniform_gain_needs_final_white_and_the_same_letters() {
    let edges = |value| OpeningEdges {
        area: RectI {
            x: 0,
            y: 0,
            w: 256,
            h: 720,
        },
        values: vec![value; 256],
        white: 4,
    };
    let old = edges(96);
    let mut new = edges(126);
    assert!(new.finished_fade(&old));
    assert!(!old.finished_fade(&new));
    assert!(!new.finished_fade(&new));
    assert!(!edges(0).finished_fade(&old));
    assert!(!new.finished_fade(&edges(0)));
    new.white = 3;
    assert!(!new.finished_fade(&old));
    new.white = 4;
    new.values[120] = 0;
    assert!(!new.finished_fade(&old));
    for (i, v) in new.values.iter_mut().enumerate() {
        *v = if i % 2 == 0 { 144 } else { 108 };
    }
    assert!(!new.finished_fade(&old));
    let mut few = edges(0);
    few.values[..50].fill(96);
    let mut brighter = edges(0);
    brighter.values[..50].fill(126);
    assert!(!brighter.finished_fade(&few));
}

#[test]
#[ignore = "08 WGC cards, synthetic opacity ramp, no OCR"]
fn first_read_on_a_simulated_ramp() {
    let mut loc = CardLocator::default();
    let bg = img("inventory-restored.png");
    let mut early = [0; 3];
    let mut normal = 0;
    for (file, x) in [
        ("chest-leg.png", 1945),
        ("chest-rare.png", 2018),
        ("set-damage.png", 1870),
        ("helm-combo.png", 1850),
        ("helm-equipped.png", 1992),
        ("eternal-helm.png", 1992),
        ("eternal-pants.png", 1992),
        ("eternal-hammer.png", 1992),
    ] {
        let actual = img(file);
        let cards = loc.find::<false>(&actual, SIZE, x).unwrap();
        for (i, pct) in [65, 84, 90].into_iter().enumerate() {
            let prior = fade(&actual, &bg, pct);
            let t = Instant::now();
            let read = t + Duration::from_millis(32);
            let next = t + Duration::from_millis(64);
            let mut card = loc.find::<false>(&prior, SIZE, x).map(|old| {
                let opening = OpeningCard::new(&prior, SIZE, old.hovered, t);
                assert!(!opening.dispatchable(t, true));
                opening
            });
            let mut card = if card
                .as_mut()
                .is_some_and(|c| c.observe(&actual, SIZE, cards.hovered, read))
            {
                card.unwrap()
            } else {
                OpeningCard::new(&actual, SIZE, cards.hovered, read)
            };
            assert!(!card.can_scan(read), "{file} {pct}");
            assert!(!card.dispatchable(read, false), "{file} {pct}");
            if card.dispatchable(read, true) {
                early[i] += 1;
                card.attempts = 1;
                assert!(!card.dispatchable(read, true));
                card.attempts = 0;
            }
            assert!(card.observe(&actual, SIZE, cards.hovered, next));
            assert!(card.can_scan(next) && card.dispatchable(next, true));
            normal += 1;
        }
    }
    // A swap can occupy the same card bounds. Demand the old lettering,
    // even if the new tooltip is fully opaque at the same coordinates.
    let old = fade(&img("eternal-helm.png"), &bg, 84);
    let new = img("eternal-pants.png");
    let rect = loc.find::<false>(&new, SIZE, 1992).unwrap().hovered;
    let t = Instant::now();
    let read = t + Duration::from_millis(32);
    let mut card = OpeningCard::new(&old, SIZE, rect, t);
    assert!(card.observe(&new, SIZE, rect, read));
    assert!(!card.dispatchable(read, true));
    println!("simulated 32ms steps, earlier focus reads {early:?}, normal reads {normal}");
    assert_eq!(early, [0, 7, 6]);
    assert_eq!(normal, 24);
}

#[test]
#[ignore = "08 WGC and 25BM-5 selection in D4_IMPORT_EXPORT, Windows ORT"]
fn focus_first_and_no_stale_marks_on_replacement() {
    let root = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let source: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(root.join("25BM-5.json")).unwrap()).unwrap();
    let build = source.build.with_item_power();
    let targets = &build.variants[source.variant].gear_affixes;
    let mut scanner = AffixScanner::new(Path::new("../data"), true);
    scanner.set_build(&build, build.core_affixes.clone());
    let bg = img("inventory-restored.png");
    let chest = img("chest-leg.png");
    let prior = fade(&chest, &bg, 84);
    let next = img("eternal-pants.png");
    let open = |scanner: &mut AffixScanner| {
        let before = scanner.scans_started();
        let t = Instant::now();
        scanner.update(&prior, SIZE, targets, true, 1945, true, Some(t));
        assert_eq!(scanner.scans_started(), before);
        // Inject elapsed frame time only, never readiness or card identity.
        scanner.cards[0].opening.as_mut().unwrap().first_seen = Instant::now() - Duration::from_millis(32);
        scanner.update(&chest, SIZE, targets, true, 1945, true, Some(t));
        assert_eq!(scanner.scans_started(), before + 1);
        assert_eq!(scanner.take_frame_timing().unwrap().ready, Some("fade"));
        assert_eq!(scanner.in_flight.unwrap().0, 0);
        assert!(scanner.views() == [None, None]);
    };
    open(&mut scanner);
    let start = Instant::now();
    loop {
        scanner.update(&chest, SIZE, targets, true, 1945, true, Some(start));
        if let [Some(focus), Some(equipped)] = scanner.views() {
            assert_eq!((focus.stats.len(), equipped.stats.len()), (2, 2));
            assert_eq!(scanner.scans_started(), 2);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", scanner.issue());
        thread::sleep(Duration::from_millis(20));
    }
    scanner.clear();
    open(&mut scanner);
    let start = Instant::now();
    let mut rejected = false;
    loop {
        scanner.update(&next, SIZE, targets, true, 1992, true, Some(start));
        if let Some(trace) = scanner.take_scan_trace() {
            if trace["scan"] == 3 {
                assert_eq!(trace["changed"], false);
                rejected = true;
            }
        }
        assert!(scanner.views()[1].is_none());
        if let Some(focus) = scanner.views()[0] {
            assert_eq!(focus.slot, "裤子");
            assert_eq!(focus.item_power(), Some((900, 900)));
            assert!(rejected);
            assert_eq!(scanner.scans_started(), 4);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", scanner.issue());
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "25BM-5 in D4_IMPORT_EXPORT, packaged Windows ORT"]
fn replace_a_running_read_with_a_complete_pair() {
    let root = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let source: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(root.join("25BM-5.json")).unwrap()).unwrap();
    let build = source.build.with_item_power();
    let targets = &build.variants[source.variant].gear_affixes;
    let mut scanner = AffixScanner::new(Path::new("../data"), true);
    scanner.set_build(&build, build.core_affixes.clone());
    let old = img("eternal-helm.png");
    let pair = img("chest-leg.png");
    let pair2 = img("helm-combo.png");
    // First pair warms the worker. Alternate uninterrupted and interrupted
    // reads with the same final two cards, never injecting OCR outcomes.
    for (step, delay) in [0, 20, 0, 55, 20, 0, 55, 20, 55].into_iter().enumerate() {
        scanner.clear();
        let before = scanner.scans_started();
        let mut stale = None;
        let first = Instant::now();
        if delay > 0 {
            while scanner.scans_started() == before {
                scanner.update(&old, SIZE, targets, true, 1992, true, Some(first));
                if scanner.scans_started() == before {
                    thread::sleep(Duration::from_millis(30));
                }
                assert!(first.elapsed() < Duration::from_secs(2));
            }
            assert!(scanner.views() == [None, None]);
            thread::sleep(Duration::from_millis(delay));
        }
        let start = Instant::now();
        let mut next = start;
        let mut focus = None;
        let mut done = [None, None];
        let (image, x, rows, slot) = if step % 2 == 0 {
            (&pair, 1945, [2, 2], "胸甲")
        } else {
            (&pair2, 1850, [2, 1], "头盔")
        };
        loop {
            let now = Instant::now();
            let fresh = now >= next;
            if fresh { next = now + Duration::from_millis(30); }
            scanner.update(image, SIZE, targets, true, x, fresh, Some(start));
            if let Some(trace) = scanner.take_scan_trace() {
                if trace["current_generation"] == false {
                    assert_eq!(trace["changed"], false);
                    assert!(stale.is_none());
                    stale = Some(trace);
                } else {
                    let index = trace["card"].as_u64().unwrap() as usize;
                    assert_eq!(trace["result"], "view");
                    assert!(done[index].replace(trace).is_none());
                }
            }
            for (side, item) in scanner.views().iter().enumerate() {
                if let Some(view) = item {
                    assert_eq!(view.slot, slot);
                    assert_eq!(view.stats.len(), rows[side]);
                    if side == 0 { focus.get_or_insert(start.elapsed()); }
                }
            }
            if scanner.views().iter().all(Option::is_some) {
                let both = start.elapsed();
                assert_eq!(delay > 0, stale.is_some());
                assert_eq!(scanner.scans_started() - before, 2 + u64::from(delay > 0));
                assert!(done.iter().all(Option::is_some));
                let ms = |d: Duration| d.as_secs_f64() * 1000.0;
                let record = serde_json::json!({
                    "step": step, "interrupt": delay, "slot": slot, "rows": rows,
                    "focus_ms": ms(focus.unwrap()), "pair_ms": ms(both),
                    "stale": stale.as_ref().map(|s| &s["result"]),
                    "stale_ms": stale.as_ref().map(|s| &s["ocr_ms"]),
                    "ocr_ms": done.each_ref().map(|s| s.as_ref().unwrap()["ocr_ms"].clone()),
                });
                println!("PAIR {record}");
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(3), "{:?}", scanner.card_status());
            thread::sleep(Duration::from_millis(2));
        }
        thread::sleep(Duration::from_millis(30));
    }
}

#[test]
#[ignore = "08 WGC and packaged Windows ORT"]
fn cancelled_after_one_batch_drops_partial_lines_and_keeps_the_worker() {
    let input = img("eternal-helm.png");
    let crop = CardLocator::default().find::<false>(&input, SIZE, 1992).unwrap().hovered;
    let mut pixels = Vec::new();
    for y in crop.y..crop.y + crop.h {
        let i = (y as usize * SIZE.0 + crop.x as usize) * 4;
        pixels.extend_from_slice(&input[i..i + crop.w as usize * 4]);
    }
    let mut worker = OcrWorker::start(Path::new("../data/assets/ocr")).unwrap();
    let read = |worker: &mut OcrWorker| {
        let response = worker.read_crop(crop, SIZE.1, &pixels, true).unwrap().unwrap();
        assert!(response.lines.len() > 6);
        serde_json::to_vec(&response.lines).unwrap()
    };
    let original = read(&mut worker);
    let checks = std::cell::Cell::new(0);
    let stop = || {
        checks.set(checks.get() + 1);
        checks.get() > 1
    };
    let cancelled = worker.read_cancellable(crop, SIZE.1, &pixels, true, true, &stop).unwrap();
    assert!(checks.get() > 1 && cancelled.is_none());
    assert_eq!(original, read(&mut worker));
}
