//! Opt-in checks on original frames. Static inspection uses the current
//! frame alone. Only demand() retains state across recorded captures.
use super::*;
use crate::{
    affix_card::{CardLocator, LocatedCards},
    matcher::RectI,
    scene::{PanelInput, Scene},
};
use std::{fs, io::Write, path::PathBuf};

use super::super::slot::{candidates, unique, Probe};
fn coords(r: RectI) -> [i32; 4] {
    [r.x, r.y, r.w, r.h]
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    path: PathBuf,
    client: [usize; 4],
    pointer: Option<(i32, i32)>,
    // Manual direction labels; missing means unreviewed.
    expected: Option<String>,
    // Optional independent check on the recognized guide and its placement.
    expect_panel: Option<bool>,
    // For a reviewed guide: [focus, worn], each null or [target index, marked stat rows].
    expect_affixes: Option<[Option<(usize, usize)>; 2]>,
    // Require (or exclude) actual use of the adjacent artwork fallback.
    expect_icon: Option<bool>,
    // A reviewed fade retains its original label for historical comparison.
    #[serde(default)]
    card_transition: bool,
}
impl Case {
    fn pixels(&self) -> (Vec<u8>, (usize, usize)) {
        load_original(&self.path, self.client)
    }
}
fn cases() -> Vec<Case> {
    let v: Vec<Case> =
        serde_json::from_slice(&fs::read(std::env::var_os("D4_SLOT_CASES").unwrap()).unwrap())
            .unwrap();
    let mut ids = std::collections::HashSet::new();
    assert!(!v.is_empty() && v.iter().all(|s| !s.id.is_empty() && ids.insert(&s.id)));
    v
}

fn geometry([x, _, w, _]: [i32; 4], cards: LocatedCards) -> Option<bool> {
    let focus = cards.hovered;
    let mut left = focus.x;
    let mut right = focus.x + focus.w;
    if let Some(peer) = cards.equipped {
        left = left.min(peer.x);
        right = right.max(peer.x + peer.w);
    }
    let side = if x + w <= left {
        true
    } else if right <= x {
        false
    } else {
        return None;
    };
    if cards
        .equipped
        .is_some_and(|other| (other.x > focus.x) != side)
    {
        return None;
    }
    Some(side)
}
fn direction(d: Option<bool>) -> &'static str {
    match d {
        Some(true) => "right",
        Some(false) => "left",
        None => "unknown",
    }
}
fn card_bounds((hovered, equipped): (RectI, Option<RectI>)) -> ([i32; 4], Option<[i32; 4]>) {
    (coords(hovered), equipped.map(coords))
}

#[test]
#[ignore = "requires original D4_SLOT_CASES, D4_SLOT_RESULTS"]
fn compare() {
    use crate::runtime::{schedule::CardTask, WorkMode};
    let mut gpu = Hardware::new();
    let guide = std::env::var_os("D4_SLOT_GUIDE").map(|path| {
        let path = PathBuf::from(path);
        let plan = crate::desktop_session::DesktopSession::new(path.clone())
            .poll()
            .unwrap();
        let build = plan
            .build
            .with_item_power()
            .with_class_hints()
            .with_skill_plans();
        (
            crate::native_ocr::OcrWorker::start(std::path::Path::new("../../data/assets/ocr"))
                .unwrap(),
            build,
            (path, plan.revision, plan.variant),
        )
    });
    let mut selection = guide.as_ref().map(|(_, build, (_, _, variant))| {
        let mut scanner =
            crate::affix::AffixScanner::new(std::path::Path::new("../../data"), false);
        scanner.apply_selection(build, *variant, build.core_affixes.clone(), true);
        scanner
    });
    let mut guide = guide;
    let always = guide.is_none();
    let audit = std::env::var_os("D4_SLOT_ICON_AUDIT").is_some();
    let paint_all = std::env::var_os("D4_SLOT_PAINT").is_some();
    assert!(
        !paint_all || !always,
        "D4_SLOT_PAINT requires D4_SLOT_GUIDE"
    );
    let mut log = fs::File::create_new(std::env::var_os("D4_SLOT_RESULTS").unwrap()).unwrap();
    let mut loc = CardLocator::default();
    let mut errors = vec![];
    let mut excluded = Vec::new();
    let mut checked = 0;
    for case in cases() {
        let (p, source) = case.pixels();
        let [x, y, w, h] = case.client;
        let size = (w, h);
        gpu.detector.request_slot = always;
        let tex = gpu.upload(&p, source);
        assert!(gpu
            .detector
            .dispatch(&gpu.dev, &gpu.ctx, &tex, (x, y), size)
            .unwrap());
        let mut found = gpu.detector.read(&gpu.ctx).unwrap();
        let client: Vec<u8> = p
            .chunks_exact(source.0 * 4)
            .skip(y)
            .take(h)
            .flat_map(|row| row[x * 4..(x + w) * 4].iter().copied())
            .collect();
        found.refine(&client, size);
        let mut f = ClassFrame::new(&client, w, h).unwrap();
        f.gpu = Some(found);
        let frame = crate::paragon::Frame {
            pixels: &client,
            width: w,
            height: h,
        };
        let scene = crate::scene::classify(&frame, f);
        let input = PanelInput::detect(scene, f);
        let eligible = scene == Scene::Equipment
            && matches!(input, PanelInput::KeyboardMouse | PanelInput::Xbox);
        let pointer = input.pointer(case.pointer.unwrap_or((-1, -1)));
        let source = f.equipment_pointer(pointer);
        let origin = source.0;
        let mut old_cards = None;
        let mut old = None;
        let mut reading = crate::affix::CardReadings::default();
        let mut icon = None;
        let mut resolve_us = None;
        let mut icon_audit = None;
        let mut body_edges = None;
        let mut choice = None;
        let (new_cards, new) = if let Some((ocr, build, (_, _, variant))) = guide.as_mut() {
            // Check which task this panel could own, without inventing a
            // second frame for the page confirmation in route().
            let targets = &build.variants[*variant].gear_affixes;
            let mode = if eligible {
                WorkMode::Equipment
            } else {
                WorkMode::Idle
            };
            let task =
                CardTask::select(mode, targets, None).at_pointer(&frame, pointer, Some(found));
            let scanner = selection.as_mut().unwrap();
            let inspected = matches!(task, CardTask::Equipment(..));
            let request = if let CardTask::Equipment(_, focus) = task {
                choice = scanner.inspect_cards(ocr, &frame, build, *variant, focus, input, source);
                let [hovered, equipped] = scanner.card_bounds();
                old_cards = hovered.map(|r| (r, equipped));
                old = scanner.opens_right;
                body_edges = scanner.body_edges;
                scanner.slot_request(input, h)
            } else {
                None
            };
            if let Some(r) = request {
                // Static verification only: sample this same resident texture.
                // Live scheduling is measured separately by demand().
                gpu.detector.request_slot = true;
                assert!(gpu
                    .detector
                    .dispatch(&gpu.dev, &gpu.ctx, &tex, (x, y), size)
                    .unwrap());
                gpu.detector.read(&gpu.ctx).unwrap();
                let anchor = body_edges.zip(old_cards.map(|(hovered, _)| hovered));
                let start = Instant::now();
                let (direction, matched) = r.resolve(gpu.detector.slot, old, &frame, anchor);
                resolve_us = Some(start.elapsed().as_secs_f64() * 1e6);
                icon = matched;
                // Apply the same observation through the live acceptance path.
                // A settled request must not schedule the identical search again.
                let changed = scanner.accept_slot(r, input, gpu.detector.slot, &frame);
                assert_eq!(changed, old != direction, "{}: slot redraw", case.id);
                assert_eq!(scanner.opens_right, direction, "{}: slot result", case.id);
                assert!(
                    scanner.slot_request(input, h).is_none(),
                    "{}: repeated probe",
                    case.id
                );
                // Diagnostic only. Also compare against slots already resolved
                // by a focus frame, without changing the real input evidence.
                if audit && !case.card_transition && body_edges.is_some() {
                    let sample = r.matching_icon(&frame, anchor);
                    let mut times = Vec::with_capacity(100);
                    for _ in 0..100 {
                        let t = Instant::now();
                        let hit = r.matching_icon(std::hint::black_box(&frame), anchor);
                        times.push(t.elapsed().as_nanos());
                        assert_eq!(sample.map(|m| m.bounds), hit.map(|m| m.bounds));
                    }
                    times.sort_unstable();
                    icon_audit = Some(serde_json::json!({
                        "hit":sample.map(|m|(m.bounds,m.score)),
                        "p50_ns":times[49],"p95_ns":times[94]
                    }));
                }
            }
            if inspected {
                reading = scanner.readings();
            }
            let index = reading.views[0].map(|view| view.target_index);
            (index.and(old_cards), index.and(scanner.opens_right))
        } else {
            let located = eligible
                .then(|| loc.find::<false>(&client, size, origin))
                .flatten();
            old_cards = located.map(|c| (c.hovered, c.equipped));
            old = located.and_then(|c| match c.equipped {
                Some(peer) => Some(peer.x > c.hovered.x),
                None => crate::affix::single_card_direction(c.hovered, origin, w),
            });
            let slot = gpu.detector.slot.bounds();
            let cards = slot
                .filter(|_| eligible)
                .and_then(|[x, _, w, _]| loc.find::<false>(&client, size, x + w / 2));
            (cards.map(|c| (c.hovered, c.equipped)), slot.zip(cards).and_then(|(s, c)| geometry(s, c)))
        };
        let requested = gpu.detector.request_slot;
        let slot = gpu.detector.slot.bounds();
        let words = if requested {
            gpu.detector
                .slot_probe
                .as_ref()
                .unwrap()
                .read(&gpu.ctx)
                .unwrap()
        } else {
            [0; 1 + 32 * 14]
        };
        if requested {
            assert_eq!(gpu.detector.slot, unique(&words));
        }
        // Check placement only after recognition. No manual labels or invented
        // pointer coordinates are used to lay out the guide.
        let mut rails = None;
        let mut panel = None;
        let mut paint = None;
        let mut text_paint = None;
        let index = reading.views[0].map(|view| view.target_index);
        assert!(!input.masks_mouse() || reading.views.iter().flatten().all(|v| v.compare_key != Some("Alt")));
        if let (Some((_, build, (dir, revision, variant))), Some(view), Some((hovered, equipped))) =
            (&guide, reading.views[0], new_cards)
        {
            let bounds = [Some(hovered), equipped];
            rails = body_edges.map(|e| [e.left, e.right, e.left_top, e.right_top]);
            let feedback = crate::feedback::Feedback {
                cards: reading.status,
                bounds,
                body_edges,
                opens_right: new,
                ..Default::default()
            };
            panel = crate::overlay::Direct2DOverlay::replay_target_bounds(
                dir,
                (*revision, *variant, view.target_index),
                feedback,
                (w as i32, h as i32),
            );
            if let Some(rect) = panel.filter(|_| !case.card_transition) {
                assert!(!feedback.overlaps(rect), "{}: guide covers card", case.id);
                if let Some([x, y, w, h]) = slot.or(icon.map(|m| m.bounds)) {
                    assert!(
                        rect.x >= x + w
                            || rect.x + rect.w <= x
                            || rect.y >= y + h
                            || rect.y + rect.h <= y,
                        "{}: guide covers slot",
                        case.id
                    );
                }
                if paint_all || case.expect_panel == Some(true) {
                    paint = Some(crate::overlay::Direct2DOverlay::inspect_target_paint(
                        dir,
                        (*revision, *variant, view.target_index),
                        build,
                        reading.views,
                        feedback,
                        &frame,
                        Some(rect),
                        slot.or(icon.map(|m| m.bounds)),
                    ));
                }
            }
            if !case.card_transition && (paint_all || case.expect_panel == Some(true)) {
                text_paint = Some(crate::overlay::Direct2DOverlay::inspect_target_paint(
                    dir,
                    (*revision, *variant, view.target_index),
                    build,
                    reading.views,
                    feedback,
                    &frame,
                    None,
                    slot.or(icon.map(|m| m.bounds)),
                ));
            }
        }
        if case.card_transition {
            excluded.push(case.id.clone());
        } else {
            if let Some(want) = case.expect_affixes {
                assert!(!always, "expect_affixes requires D4_SLOT_GUIDE");
                let actual = reading.views.map(|view| view.map(|v| (v.target_index, v.stats.len())));
                assert_eq!(actual, want, "{}: selected gear and marked stat rows", case.id);
            }
            if let Some(want) = &case.expected {
                checked += 1;
                if want != direction(new) {
                    errors.push((case.id.clone(), want.clone(), direction(new)));
                }
            }
            if let Some(want) = case.expect_panel {
                assert!(!always, "expect_panel requires D4_SLOT_GUIDE");
                if want != panel.is_some() {
                    errors.push((
                        case.id.clone(),
                        format!("panel={want}"),
                        "placement mismatch",
                    ));
                }
            }
            if let Some(want) = case.expect_icon {
                assert!(!always, "expect_icon requires D4_SLOT_GUIDE");
                if want != icon.is_some() {
                    errors.push((
                        case.id.clone(),
                        format!("icon={want}"),
                        "icon fallback mismatch",
                    ));
                }
            }
        }
        if !case.card_transition && paint_all && case.expect_panel.is_some() {
            assert_eq!(text_paint.as_ref().is_some_and(|v| !v.is_null()), case.expect_panel.unwrap(),
                "{}: text guide visibility", case.id);
        }
        let targets = reading.views.map(|v| v.map(|v| v.target_index));
        if let [Some(a), Some(b)] = targets { assert_eq!(a, b, "{}: mixed guide slots", case.id); }
        writeln!(log,"{}",serde_json::json!({"id":case.id,"requested":requested,"index":index,"slot":slot,"count":words[0],"peaks":candidates(&words),
            "targets":targets, "choice":choice, "alt_switch":reading.views[0].is_some_and(|v| v.compare_key == Some("Alt")),
            "compare_key":reading.views[0].and_then(|v| v.compare_key),
            "scene":format!("{scene:?}"),"input":input,"origin":origin,"old":direction(old),"new":direction(new),
            "old_cards":old_cards.map(card_bounds),"new_cards":new_cards.map(card_bounds),"expected":case.expected,
            "card_transition":case.card_transition,"rails":rails,"panel":panel.map(coords),"paint":paint,"text_paint":text_paint,
            "icon":icon.map(|m|(m.bounds,m.score)),"resolve_us":resolve_us,"icon_audit":icon_audit})).unwrap();
    }
    eprintln!("Direction checks: {checked}, excluded card transitions: {excluded:?}");
    assert!(errors.is_empty(), "{errors:?}");
}

/// Opt in only after checking the surviving BGRA files against their original
/// SHA-256 manifest. Ranges are one-based, inclusive fresh-frame ordinals in
/// events.jsonl. They never refer to a compacted list of the remaining files.
struct Segments {
    ranges: Vec<[usize; 2]>,
    manifest: Vec<serde_json::Value>,
}

impl Segments {
    fn open(path: &std::path::Path) -> Option<Self> {
        let source = std::env::var_os("D4_SLOT_SEGMENTS")?;
        let ranges: Vec<[usize; 2]> = serde_json::from_slice(&fs::read(source).unwrap()).unwrap();
        let manifest: Vec<serde_json::Value> =
            serde_json::from_slice(&fs::read(path.join("manifest.json")).unwrap()).unwrap();
        assert!(!ranges.is_empty(), "empty segment list");
        let mut previous = 0;
        for &[first, last] in &ranges {
            assert!(
                previous < first && first <= last && last <= manifest.len(),
                "invalid or overlapping segment {first}..={last}"
            );
            previous = last;
        }
        Some(Self { ranges, manifest })
    }

    fn selected(&self, ordinal: usize, row: &serde_json::Value) -> Option<usize> {
        let entry = &self.manifest[ordinal - 1];
        for (key, field) in [
            ("file", "file"),
            ("client", "size"),
            ("start_us", "start"),
            ("source_us", "source"),
        ] {
            assert_eq!(
                entry.get(key).unwrap(),
                row.get(field).unwrap(),
                "frame {ordinal}: {key}"
            );
        }
        let index = self.ranges.partition_point(|&[_, last]| last < ordinal);
        let &[first, _] = self.ranges.get(index)?;
        (first <= ordinal).then_some(first)
    }
}

#[test]
#[ignore = "Original ordered WGC frames, matching D4_CARD_EXPORT and D4_SLOT_EVENTS"]
fn demand() {
    use crate::{
        affix::AffixScanner,
        capture::CapturePace,
        runtime::{
            schedule::{CardPolicy, CardTask, FrameAccess},
            Page, Plans, Publication, WorkMode,
        },
    };
    use std::time::Duration;
    let dir = PathBuf::from(std::env::var_os("D4_CARD_EXPORT").unwrap());
    let path = PathBuf::from(std::env::var_os("D4_SLOT_EVENTS").unwrap());
    let plan = crate::desktop_session::DesktopSession::new(dir)
        .poll()
        .unwrap();
    let build = plan
        .build
        .with_item_power()
        .with_class_hints()
        .with_skill_plans();
    let v = &build.variants[plan.variant];
    let plans = Plans::new(&build, plan.variant);
    // Optional, one recording per file. Use the same scanner and lifecycle
    // as normal replay. Never wait for OCR at a gap to complete the trace.
    let mut work = std::env::var_os("D4_SLOT_WORK").map(|p| fs::File::create_new(p).unwrap());
    let trace_work = work.is_some();
    let make_scanner = || {
        let mut scanner = AffixScanner::new(std::path::Path::new("../../data"), trace_work);
        scanner.apply_selection(&build, plan.variant, build.core_affixes.clone(), true);
        scanner
    };
    let mut scanner = make_scanner();
    let mut pace = CapturePace::default();
    let mut gpu = Hardware::new();
    let mut log = fs::File::create_new(std::env::var_os("D4_SLOT_RESULTS").unwrap()).unwrap();
    let mut scenes = crate::scene::SceneTracker::default();
    let mut page = Page::default();
    let segments = Segments::open(&path);
    let segmented = segments.is_some();
    // Only explicitly reviewed recording boundaries reset state. Never derive
    // a change of input or a page transition from the old detector's output.
    let mut restarts: std::collections::HashSet<String> = std::env::var("D4_SLOT_RESTART")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    assert!(
        segments.is_none() || restarts.is_empty(),
        "use segment boundaries instead of D4_SLOT_RESTART in segmented mode"
    );
    // Optional sidecar keeps the historical one-row-per-frame output intact.
    // Only replay polls actually recorded after a retained capture.
    let mut polls = std::env::var_os("D4_SLOT_POLLS").map(|p| fs::File::create_new(p).unwrap());
    let with_polls = polls.is_some();
    let (send, recv) = std::sync::mpsc::sync_channel(24);
    let reader = std::thread::spawn(move || {
        let mut ordinal = 0;
        let mut previous = None;
        let mut retained = None;
        for line in fs::read_to_string(path.join("events.jsonl"))
            .unwrap()
            .lines()
        {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            assert_ne!(row["dropped"], true, "missing fresh capture");
            let at = row["start"].as_u64().unwrap();
            assert!(previous.replace(at).is_none_or(|prev| prev <= at));
            let Some(name) = row["file"].as_str() else {
                assert_eq!(row["fresh"], false);
                if let Some((first, captured)) = retained {
                    if with_polls && (!segmented || at - captured <= 500_000) {
                        send.send((ordinal, first, row, None)).unwrap();
                    }
                }
                continue;
            };
            retained = None;
            assert_eq!(row["fresh"], true);
            ordinal += 1;
            assert_eq!(name, format!("{ordinal:05}.bgra"));
            let first = if let Some(s) = &segments {
                let Some(first) = s.selected(ordinal, &row) else {
                    continue;
                };
                first
            } else {
                1
            };
            let bytes = fs::read(path.join(name)).unwrap();
            retained = Some((first, at));
            send.send((ordinal, first, row, Some(bytes))).unwrap();
        }
        if let Some(s) = segments {
            assert_eq!(ordinal, s.manifest.len(), "incomplete events.jsonl");
        }
    });
    let mut base = None;
    let mut count = 0;
    let mut last = None;
    let mut segment_start = 1;
    let mut p = Vec::new();
    for (ordinal, first, row, pixels) in recv {
        let fresh = pixels.is_some();
        let name = row["file"].as_str().unwrap_or("poll");
        let at = row["start"].as_u64().unwrap();
        let size: (usize, usize) = serde_json::from_value(row["size"].clone()).unwrap();
        if !fresh {
            let (prev, _, dimensions) = last.expect("poll without original");
            assert_eq!((ordinal, size), (prev, dimensions));
        } else if restarts.remove(name) || ordinal == first {
            segment_start = ordinal;
            if count > 0 {
                // No OCR replies, card caches, GPU hints or scene votes cross a gap.
                scanner.revoke_input();
                scanner = make_scanner();
                gpu.detector = Detector::new(&gpu.dev).unwrap();
                scenes = Default::default();
                page = Page::default();
                pace = Default::default();
                base = None;
            }
        } else if let Some((prev, timestamp, dimensions)) = last {
            assert_eq!(ordinal, prev + 1, "{name}: missing frame");
            if segmented {
                assert_eq!(size, dimensions, "{name}: changed capture size");
                assert!(
                    at - timestamp <= 500_000,
                    "{name}: split at the recording gap"
                );
            }
        }
        if let Some(bytes) = pixels {
            last = Some((ordinal, at, size));
            p = bytes;
            count += 1;
        }
        let (first, start) = *base.get_or_insert_with(|| (at, Instant::now()));
        let due = Duration::from_micros(at - first);
        std::thread::sleep(due.saturating_sub(start.elapsed()));
        let (w, h) = size;
        assert!(h >= 1080 && p.len() == w * h * 4);
        // Only a fresh capture can supply slot evidence. Honour the pre-capture
        // details switch when recorded. Legacy recordings use the historical
        // always-open comparison and retain null in the output.
        let probe = row.get("probe");
        let details = probe.is_none_or(|p| p["details_before"].as_bool().unwrap());
        let request = (fresh && details && page.mode == WorkMode::Equipment)
            .then(|| scanner.slot_request(scenes.input, h))
            .flatten();
        let frame = crate::paragon::Frame {
            pixels: &p,
            width: w,
            height: h,
        };
        let revoked = if fresh {
            let tex = gpu.upload(&p, size);
            gpu.detector.request_slot = request.is_some();
            let mut found = gpu.run(&tex, size);
            found.refine(&p, size);
            let mut f = ClassFrame::new(&p, w, h).unwrap();
            f.gpu = Some(found);
            let scene = crate::scene::classify(&frame, f);
            scenes.observe_frame(scene, Some(f))
        } else {
            false
        };
        let input = scenes.input;
        if revoked {
            scanner.revoke_input();
        }
        // Old logs without button events can only use the visual evidence.
        let pointer = serde_json::from_value(row["pointer"].clone()).unwrap();
        let started = Instant::now();
        let access = FrameAccess::new(&scenes, true);
        let mode = access.next_mode(page.mode, || false);
        if page.mode != mode {
            scanner.clear();
            page = Page {
                mode,
                ..Default::default()
            };
        }
        let task = CardTask::route(access, &v.gear_affixes, None, &frame, pointer);
        let route_ns = started.elapsed().as_nanos();
        let active = matches!(task, CardTask::Equipment(..));
        let global = matches!(task, CardTask::Global(_));
        let skipped = matches!(task, CardTask::Skip);
        let policy = access.card_policy();
        assert!(
            policy != CardPolicy::Skip || skipped,
            "{name}: disallowed task"
        );
        assert!(
            !global || policy == CardPolicy::AllowGlobal,
            "{name}: global fallback"
        );
        assert!(
            !active || mode == WorkMode::Equipment,
            "{name}: inactive equipment"
        );
        let scans_before = scanner.scans_started();
        // Observe focus continuity only. Do not create any F8 or input event.
        scanner.track_comparison_focus();
        let now = Instant::now();
        task.run(
            &mut scanner,
            scenes.gpu,
            &frame,
            input.pointer(pointer),
            fresh,
            None,
            &mut pace,
            now,
        );
        let mut accepted = false;
        let alt = row["alt"].as_bool();
        let compare_y = row["compare_y"].as_bool();
        let alternate = if input == PanelInput::Xbox { compare_y } else { alt };
        let decision = if active || global {
            scanner.select_live_slot(v, &build.class_name, &frame, input, alternate).1
        } else {
            None
        };
        let same_focus = scanner.check_comparison_focus(&frame, fresh).same;
        if !fresh {
            assert_eq!(scans_before, scanner.scans_started(), "scan on a cached frame");
        }
        if active {
            if let Some(r) = request {
                accepted = scanner.slot_request(input, h) == Some(r);
                scanner.accept_slot(r, input, gpu.detector.slot, &frame);
            }
        }
        let (readings, feedback, _) = page.feedback(&scanner, !skipped && !global, false, now);
        let mut publication = Publication::compose(
            &page,
            &plans,
            access,
            Some(pointer),
            feedback,
            readings.views,
        );
        if global {
            publication.global_card(&scanner, policy);
        }
        let published = publication
            .content
            .affixes
            .map(|view| view.map(|v| v.target_index));
        assert!(!input.masks_mouse() || publication.content.affixes.iter().flatten().all(|v| v.compare_key != Some("Alt")));
        let equipment_state = (mode == WorkMode::Equipment).then(|| {
            publication.status(
                &page,
                false,
                active,
                if fresh { crate::capture::CaptureStatus::NewFrame }
                else { crate::capture::CaptureStatus::Unchanged },
                false,
                size,
            )
        });
        if skipped {
            assert_eq!(
                scanner.scans_started(),
                scans_before,
                "{name}: unexpected scan"
            );
            assert!(
                scanner.card_bounds().iter().all(Option::is_none),
                "{name}: stale bounds"
            );
        }
        if revoked || skipped {
            assert_ne!(
                equipment_state,
                Some(crate::desktop_session::OverlayState::Affixes)
            );
            assert!(
                !accepted
                    && scanner.views().iter().all(Option::is_none)
                    && published.iter().all(Option::is_none),
                "{name}: stale card"
            );
        }
        let recorded = row["views"].as_array().map(|views| {
            views.iter().map(|v| v["index"].as_u64()).collect::<Vec<_>>()
        });
        let target = if fresh { &mut log } else { polls.as_mut().unwrap() };
        writeln!(target,"{}",serde_json::json!({"file":row["file"],"input":input,"revoked":revoked,
            "fresh":fresh,"alt":alt,"compare_y":compare_y,"choice":decision,"recorded":recorded,"submitted":row["submitted"],
            "recorder":probe,"same_focus":same_focus,
            "cache":scanner.cache_diagnostics(),"generations":scanner.card_generations(),
            "ordinal":ordinal,"segment_start":segment_start,"start_us":at,"policy":format!("{policy:?}"),
            "pending":scenes.needs_confirmation(),"global":global,"skipped":skipped,
            "show":publication.show,"guidance":publication.guidance,"published":published,
            "equipment_state":equipment_state,"route_ns":route_ns,
            "pointer":input.pointer(pointer),"mode":format!("{mode:?}"),"category":scenes.gpu.and_then(|g| g.bag).and_then(|b| b.selected),
            "scans":scanner.scans_started(),"equipment":active,
            "requested":request.is_some(),"accepted":accepted,"slot":request.and_then(|_|gpu.detector.slot.bounds()),"bounds":scanner.card_bounds().map(|b|b.map(coords)),"index":scanner.views()[0].map(|v|v.target_index),"direction":direction(scanner.opens_right),"lag_us":start.elapsed().saturating_sub(due).as_micros()})).unwrap();
        // Record dispatch and delivery independently: a poll can drain two
        // replies without launching a scan. Scan numbers restart per segment.
        if let Some(work) = &mut work {
            let scan = scanner.scans_started();
            let mut replies = Vec::new();
            while let Some(reply) = scanner.take_scan_trace() {
                replies.push(reply);
            }
            if scan != scans_before || !replies.is_empty() {
                writeln!(work, "{}", serde_json::json!({
                    "segment_start":segment_start, "ordinal":ordinal, "start_us":at,
                    "fresh":fresh, "input":input,
                    "dispatched":(scan != scans_before).then_some(scan), "replies":replies,
                })).unwrap();
            }
        }
    }
    reader.join().unwrap();
    assert!(count > 0);
    assert!(
        restarts.is_empty(),
        "unmatched capture boundaries: {restarts:?}"
    );
}

#[test]
#[ignore = "Release A/B on D3D11 hardware, same manifest as compare"]
fn performance() {
    let mut gpu = Hardware::new();
    let dxgi: windows::Win32::Graphics::Dxgi::IDXGIDevice = gpu.dev.cast().unwrap();
    let desc = unsafe { dxgi.GetAdapter().unwrap().GetDesc().unwrap() };
    eprintln!(
        "Adapter: {}",
        String::from_utf16_lossy(&desc.Description).trim_end_matches('\0')
    );
    gpu.detector.slot_probe = Some(Probe::new(&gpu.dev).unwrap());
    let mut log = fs::File::create_new(std::env::var_os("D4_SLOT_RESULTS").unwrap()).unwrap();
    let freq = gpu.query(D3D11_QUERY_TIMESTAMP_DISJOINT);
    let start = gpu.query(D3D11_QUERY_TIMESTAMP);
    let end = gpu.query(D3D11_QUERY_TIMESTAMP);
    for case in cases() {
        let (p, source) = case.pixels();
        let [x, y, w, h] = case.client;
        let size = (w, h);
        let tex = gpu.upload(&p, source);
        let mut last = None;
        for round in 0..36 {
            // The frame is resident. Benchmark repeated work, never interpret
            // these dispatches as a sequence of input events.
            let mut timings = Vec::new();
            for enabled in [false, true, true, false] {
                gpu.detector.request_slot = enabled;
                unsafe {
                    gpu.ctx.Begin(&freq);
                    gpu.ctx.End(&start);
                    assert!(gpu
                        .detector
                        .dispatch(&gpu.dev, &gpu.ctx, &tex, (x, y), size)
                        .unwrap());
                    gpu.ctx.End(&end);
                    gpu.ctx.End(&freq);
                }
                let evidence = gpu.detector.read(&gpu.ctx).unwrap();
                let f: D3D11_QUERY_DATA_TIMESTAMP_DISJOINT = unsafe { gpu.result(&freq) };
                let a: u64 = unsafe { gpu.result(&start) };
                let b: u64 = unsafe { gpu.result(&end) };
                // Separate host measurement without timing query commands.
                let t = Instant::now();
                gpu.detector
                    .dispatch(&gpu.dev, &gpu.ctx, &tex, (x, y), size)
                    .unwrap();
                let observed = gpu.detector.read(&gpu.ctx).unwrap();
                let slot = gpu.detector.slot.bounds();
                let wall = t.elapsed().as_secs_f64() * 1e6;
                if round >= 6 {
                    assert_eq!(evidence, observed, "{}: unstable scene", case.id);
                    if let Some(prev) = last {
                        assert_eq!(prev, observed, "{}: probe interference", case.id);
                    }
                    last = Some(observed);
                    if !f.Disjoint.as_bool() && f.Frequency > 0 && b >= a {
                        timings.push(serde_json::json!({"enabled":enabled,"gpu_us":(b-a) as f64*1e6/f.Frequency as f64,"wall_us":wall,"slot":slot}));
                    }
                }
            }
            if timings.len() == 4 {
                writeln!(
                    log,
                    "{}",
                    serde_json::json!({"id":case.id,"round":round,"samples":timings})
                )
                .unwrap();
            }
        }
    }
}
