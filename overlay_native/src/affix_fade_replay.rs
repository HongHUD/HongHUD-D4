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
