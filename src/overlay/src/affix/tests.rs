use super::*;

#[test]
fn slot_probe_only_belongs_to_one_recognized_single() {
    use crate::scene::PanelInput::{Xbox, KeyboardMouse, Uncertain};
    let item = RectI { x: 1065, y: 142, w: 540, h: 1298 };
    let one = [Some(item), None];
    let request = SlotRequest::new(7, 11, Xbox, one).unwrap();
    assert_eq!(request.direction([2232, 743, 83, 124], None, Some(false)), Some(false));
    assert_eq!(request.direction([394, 364, 90, 125], None, Some(true)), Some(true));
    assert_eq!(request.direction([1020, 364, 90, 125], None, Some(true)), None);
    assert_ne!(Some(request), SlotRequest::new(8, 11, Xbox, one));
    assert_ne!(Some(request), SlotRequest::new(7, 6, Xbox, one));
    assert_ne!(Some(request), SlotRequest::new(7, 11, KeyboardMouse, one));
    assert!(SlotRequest::new(7, 11, Uncertain, one).is_none());
    assert!(SlotRequest::new(7, 11, Xbox, [Some(item), Some(item)]).is_none());
    assert!(SlotRequest::new(7, 11, Xbox, [None, Some(item)]).is_none());
}

#[test]
fn slot_direction_uses_the_single_body_instead_of_ocr_padding() {
    use crate::scene::PanelInput::KeyboardMouse;
    // Geometry only, measured on the original necklace report and EA01.
    // No pointer position or extra capture is inferred from either image.
    let cases = [
        (RectI { x: 1875, y: 326, w: 570, h: 641 },
         BodyEdges { left: 1892, right: 2428, left_top: 280, right_top: 280 },
         [2437, 233, 84, 124], false),
        (RectI { x: 517, y: 333, w: 544, h: 983 },
         BodyEdges { left: 521, right: 1057, left_top: 526, right_top: 526 },
         [422, 388, 92, 133], true),
    ];
    for (crop, rails, slot, expected) in cases {
        let request = SlotRequest::new(1, 0, KeyboardMouse, [Some(crop), None]).unwrap();
        let body = request.single_body(1440, Some((rails, crop)));
        assert_eq!(body, Some(rails));
        for prior in [None, Some(false), Some(true)] {
            assert_eq!(request.direction(slot, body, prior), Some(expected));
        }
        assert_eq!(request.direction(slot, None, None), None);
    }
}

#[test]
fn unresolved_slot_can_recheck_only_when_single_body_evidence_arrives() {
    use crate::scene::PanelInput::KeyboardMouse;
    let crop = RectI { x: 1875, y: 326, w: 570, h: 641 };
    let rails = BodyEdges { left: 1892, right: 2428, left_top: 280, right_top: 280 };
    let anchor = Some((rails, crop));
    let request = SlotRequest::new(1, 0, KeyboardMouse, [Some(crop), None]).unwrap();
    // #163 has a second rail beyond the OCR box. It cannot identify a single body.
    let wide = (BodyEdges { left: 1157, right: 2166, left_top: 158, right_top: 83 },
                RectI { x: 1153, y: 59, w: 511, h: 901 });
    let other = SlotRequest::new(1, 0, KeyboardMouse, [Some(wide.1), None]).unwrap();
    assert!(other.single_body(1351, Some(wide)).is_none());
    assert!(other.single_body(1440, anchor).is_none());
    assert!(request.needs_probe(None, 1440, anchor));
    let missing = Some(request.checked(1440, None, None));
    assert!(!request.needs_probe(missing, 1440, None));
    assert!(request.needs_probe(missing, 1440, anchor));
    let resolved = Some(request.checked(1440, None, Some(false)));
    assert!(!request.needs_probe(resolved, 1440, anchor));
    for direction in [None, Some(false), Some(true)] {
        let complete = Some(request.checked(1440, anchor, direction));
        assert!(!request.needs_probe(complete, 1440, anchor));
        assert!(!request.needs_probe(complete, 1440, None));
        assert!(other.needs_probe(complete, 1351, Some(wide)));
    }
}

#[test]
fn single_card_needs_a_source_outside_the_body() {
    let item = RectI { x: 663, y: 0, w: 540, h: 1338 };
    assert_eq!(single_card_direction(item, -1, 2560), None);
    assert_eq!(single_card_direction(item, 900, 2560), None);
    assert_eq!(single_card_direction(item, 2560, 2560), None);
    assert_eq!(single_card_direction(item, 439, 2560), Some(true));
    assert_eq!(single_card_direction(item, 1813, 2560), Some(false));
}

pub(super) fn empty_job(height: usize) -> ScanJob {
    ScanJob {
        card: 0, generation: 0, crop: RectI { x: 0, y: 0, w: 0, h: 0 },
        height, pixels: Vec::new(), targets: Vec::new(), core: Vec::new(),
        vocabulary: Arc::default(), timing: None,
    }
}

#[test]
fn f8_effects_keep_distinct_rolls_and_shared_conditions_on_the_right_side() {
    let guide = ["目标 A 40–60%", "目录代价 闪避冷却", "套装 · 计数≥2 · 激活未知", "附加目标 伤害"]
        .map(str::to_owned);
    let mut a = guide.clone();
    let mut b = guide.clone();
    a[0] = "A 45%  目录 40–60%".into();
    b[3] = "实读 +18%[x] 伤害".into();
    assert_eq!(paired_effects(&a, &b, Some(&guide)), [
        "焦点 · A 45%  目录 40–60%", "目录代价 闪避冷却",
        "套装 · 计数≥2 · 激活未知", "已装 · 实读 +18%[x] 伤害",
    ]);
    b[0] = "A 52%  目录 40–60%".into();
    assert_eq!(paired_effects(&a, &b, Some(&guide))[..2], [
        "焦点 · A 45%  目录 40–60%", "已装 · A 52%  目录 40–60%",
    ]);
    assert_eq!(paired_effects(&a, &a, Some(&guide))[0], "焦点与已装 · A 45%  目录 40–60%");
    // Different target or missing component. Do not infer common evidence.
    assert_eq!(paired_effects(&a[..1], &a[..1], None), [
        "焦点 · A 45%  目录 40–60%", "已装 · A 45%  目录 40–60%",
    ]);
    assert_eq!(paired_effects(&[], &b[..1], Some(&guide)), ["已装 · A 52%  目录 40–60%"]);
}

pub(super) fn match_rows(view: AffixView, target: &GearAffixes, lines: &[Line], height: usize) -> AffixView {
    let vocabulary = AffixVocabulary::new(target.labels.iter().map(String::as_str));
    match_core_rows(view, target, &vocabulary, lines, &empty_job(height))
}

pub(super) fn target(slot: &str, name: &str, labels: &[&str]) -> GearAffixes {
    GearAffixes {
        slot: slot.into(),
        item_power: None, effects: None,
        name: name.into(),
        labels: labels.iter().map(|label| (*label).into()).collect(),
        unresolved: 0,
    }
}

#[test]
fn input_handoff_forgets_card_ownership_and_drains_cancelled_work() {
    let mut scanner = AffixScanner::new(Path::new(""), false);
    let (reply, responses) = mpsc::channel();
    scanner.response = responses;
    scanner.in_flight = Some((0, 2));
    scanner.wheel_slot = Some(1);
    scanner.inventory_y = Some(750);
    scanner.cards[1].issue = Some(AffixIssue::NoTarget);
    reply.send(ScanReply { fresh: None, card: 0, generation: 2, outcome: Err(AffixIssue::NoTarget),
        pixels: vec![], timing: None }).unwrap();
    scanner.revoke_input();
    assert!(scanner.inventory_y.is_none() && scanner.wheel_slot.is_none());
    assert!(scanner.in_flight.is_none());
    assert!(scanner.cards.iter().all(|track| track.issue.is_none()));
    assert_eq!(scanner.card_status(), [CardStatus::Absent; 2]);
}

#[cfg(feature = "ocr-gpu")]
#[test]
fn gpu_release_rearms_preparation_without_invalidating_card_tickets() {
    let mut scanner = AffixScanner::new(Path::new(""), false);
    let (tx, rx) = mpsc::sync_channel(2);
    scanner.request = tx;
    scanner.release_gpu();
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    assert!(scanner.prepare_reader());
    assert!(matches!(rx.try_recv(), Ok(ScanRequest::Prepare)));
    scanner.clear();
    scanner.revoke_input();
    assert!(scanner.prepare_reader());
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    let tickets = scanner.card_generations();
    scanner.release_gpu();
    scanner.release_gpu();
    assert_eq!(scanner.card_generations(), tickets);
    assert!(!scanner.gpu_requested.load(Ordering::Acquire));
    assert!(scanner.prepare_reader());
    assert!(scanner.gpu_requested.load(Ordering::Acquire));
    assert!(matches!(rx.try_recv(), Ok(ScanRequest::ReleaseGpu)));
    assert!(matches!(rx.try_recv(), Ok(ScanRequest::Prepare)));
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    assert_eq!(scanner.scans_started(), 0);
}

#[cfg(feature = "ocr-gpu")]
#[test]
fn full_queue_preserves_gpu_release_and_replies_without_loading_a_model() {
    let mut scanner = AffixScanner::new(Path::new(""), false);
    let (tx, jobs) = mpsc::sync_channel(2);
    scanner.request = tx;
    assert!(scanner.prepare_reader());
    scanner.request.try_send(ScanRequest::Read(empty_job(1080), ScanTarget::Global)).unwrap();
    scanner.release_gpu();
    assert!(!scanner.prepare_sent);
    let (results, replies) = mpsc::channel();
    let (signal, _wake) = mpsc::sync_channel(1);
    worker::Worker {
        jobs, results, signal,
        unavailable: Arc::clone(&scanner.unavailable),
        generations: Arc::clone(&scanner.generations),
        gpu_requested: Arc::clone(&scanner.gpu_requested),
    }.spawn(Path::new(""), false);
    let reply = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!((reply.card, reply.generation), (0, 0));
    assert!(matches!(reply.outcome, Ok(None)) && reply.fresh.is_none());
    assert!(scanner.unavailable.get().is_none());
}

#[test]
fn expired_reads_reply_without_loading_the_ocr_model() {
    // Only generation and side are needed. No pixels, guide or ORT
    // installation may be required to retire an already cancelled pair.
    let scanner = AffixScanner::new(Path::new(""), true);
    for (side, target) in [ScanTarget::Global, ScanTarget::Equipment(None)].into_iter().enumerate() {
        let mut job = empty_job(1080);
        job.card = side;
        job.generation = 1;
        let now = Instant::now();
        job.timing = Some(ScanDispatch {
            scan: side as u64 + 1, attempt: 1, preview: false,
            first_seen: now, hover_started: None, queued_at: now, copy_ms: 0.,
        });
        scanner.generations[side].store(2, Ordering::Relaxed);
        scanner.request.send(ScanRequest::Read(job, target)).unwrap();
        let reply = scanner.response.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!((reply.card, reply.generation), (side, 1));
        assert!(matches!(reply.outcome, Ok(None)) && reply.fresh.is_none());
        let (_, trace) = reply.timing.unwrap();
        assert_eq!(trace["result"], "cancelled");
        assert_eq!(trace["cancelled_at"], "before_read");
        assert!(trace["ocr"].is_null() && trace["match_ms"].is_null());
        assert!(scanner.unavailable.get().is_none());
    }
}

#[test]
fn stopped_reader_retires_both_tickets_and_skips_global_probes() {
    let mut scanner = AffixScanner::new(Path::new(""), false);
    let (reply, responses) = mpsc::channel();
    scanner.response = responses;
    scanner.in_flight = Some((0, 2));
    scanner.queued_equipped = Some(3);
    // A completed focus may still be buffered when loading the next job fails.
    reply.send(ScanReply {
        fresh: None, card: 0, generation: 2, pixels: Vec::new(),
        outcome: Err(AffixIssue::ReadFailed), timing: None,
    }).unwrap();
    assert!(scanner.global_search_due(Instant::now()));
    scanner.unavailable.set(AffixIssue::OcrUnavailable).unwrap();
    drop(reply);
    assert!(!scanner.global_search_due(Instant::now()));
    // No capture or pixels. The terminal path must run even on a cached tick.
    let targets = [target("胸甲", "测试", &[])];
    scanner.update_global(&[], (0, 0), &targets, false, None);
    assert!(scanner.in_flight.is_none() && scanner.queued_equipped.is_none());
    assert!(matches!(scanner.response.try_recv(), Err(TryRecvError::Disconnected)));
    assert_eq!(scanner.issue(), Some(AffixIssue::OcrUnavailable));
    assert_eq!(scanner.card_status(), [CardStatus::Absent; 2]);
    assert!(!scanner.prepare_reader());
    assert!(!scanner.global_search_due(Instant::now()));
}

#[test]
fn failed_preparation_disables_card_work() {
    let mut scanner = AffixScanner::new(Path::new(""), false);
    let (tx, jobs) = mpsc::sync_channel(2);
    scanner.request = tx;
    drop(jobs);
    assert!(!scanner.prepare_reader());
    assert_eq!(scanner.issue(), Some(AffixIssue::OcrUnavailable));
    assert!(!scanner.global_search_due(Instant::now()));
    scanner.clear();
    assert!(!scanner.prepare_reader());
    assert!(!scanner.global_search_due(Instant::now()));
    assert_eq!(scanner.scans_started(), 0);
}

#[test]
fn closed_wake_channel_preserves_wait_and_reply_ownership() {
    let mut scanner = AffixScanner::new(Path::new(""), false);
    let (signal, wake) = mpsc::sync_channel(1);
    let (reply, responses) = mpsc::channel();
    scanner.wake = wake;
    scanner.response = responses;
    scanner.in_flight = Some((0, 2));
    scanner.queued_equipped = Some(3);
    reply.send(ScanReply {
        fresh: None, card: 0, generation: 2, pixels: Vec::new(),
        outcome: Ok(None), timing: None,
    }).unwrap();
    signal.send(()).unwrap();
    scanner.wait_for_reply(Duration::ZERO);
    assert!(matches!(scanner.wake.try_recv(), Err(TryRecvError::Empty)));
    drop(signal);
    let delay = Duration::from_millis(8);
    let start = Instant::now();
    scanner.wait_for_reply(delay);
    assert!(start.elapsed() >= delay);
    assert_eq!(scanner.in_flight, Some((0, 2)));
    assert_eq!(scanner.queued_equipped, Some(3));
    // The wake is only a hint. The result channel still owns both tickets.
    scanner.retire_cancelled();
    assert_eq!(scanner.in_flight, Some((1, 3)));
    assert_eq!(scanner.cache_diagnostics().expired_replies, 1);
    drop(reply);
    scanner.retire_cancelled();
    assert!(scanner.in_flight.is_none() && scanner.queued_equipped.is_none());
    assert_eq!(scanner.issue(), Some(AffixIssue::OcrUnavailable));
    assert!(!scanner.global_search_due(Instant::now()));
}

#[test]
fn cancelled_replies_retire_without_another_equipment_frame() {
    let mut scanner = AffixScanner::new(Path::new(""), false);
    let (reply, responses) = mpsc::channel();
    scanner.response = responses;
    scanner.in_flight = Some((0, 2));
    scanner.queued_equipped = Some(3);
    scanner.clear();
    scanner.retire_cancelled();
    assert_eq!(scanner.in_flight, Some((0, 2)));
    for (card, generation) in [(0,2),(1,3)] {
        reply.send(ScanReply {fresh: None, card, generation, outcome: Err(AffixIssue::NoTarget),
            pixels: vec![], timing: None}).unwrap();
        scanner.retire_cancelled();
        assert_eq!(scanner.in_flight, if card == 0 { Some((1,3)) } else { None });
        assert!(scanner.cards.iter().all(|track| track.issue.is_none()));
    }
    assert!(scanner.queued_equipped.is_none());
    assert_eq!(scanner.scans_started(), 0);
    assert_eq!(scanner.cache_diagnostics().expired_replies, 2);
}

#[test]
fn one_confirmed_comparison_can_wait_for_focus_and_both_expire_together_on_clear() {
    let mut scanner = AffixScanner::new(Path::new(""), false);
    let (tx, rx) = mpsc::sync_channel(2);
    let (reply, responses) = mpsc::channel();
    scanner.request = tx;
    scanner.response = responses;
    let targets = [target("胸甲", "测试", &["生命上限"])];
    let mut image = image::open("../../test/fixtures/blacksmith-compare.jpg").unwrap().into_rgba8();
    for pixel in image.pixels_mut() { pixel.0.swap(0, 2); }
    let tick = |scanner: &mut AffixScanner, fresh| {
        scanner.update(image.as_raw(), (1024, 576), &targets, true, 925, fresh, None)
    };
    assert!(!tick(&mut scanner, true));
    assert!(matches!(rx.try_recv(), Ok(ScanRequest::Prepare)));
    for track in &mut scanner.cards {
        track.opening.as_mut().unwrap().first_seen -= Duration::from_millis(30);
    }
    assert!(!tick(&mut scanner, true));
    let ScanRequest::Read(first, _) = rx.try_recv().unwrap() else { panic!() };
    assert_eq!(first.card, 0);
    assert!(!tick(&mut scanner, false));
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    assert!(!tick(&mut scanner, true));
    let ScanRequest::Read(second, _) = rx.try_recv().unwrap() else { panic!() };
    assert_eq!(second.card, 1);
    assert_eq!(scanner.queued_equipped, Some(second.generation));
    assert_eq!(scanner.generations[0].load(Ordering::Relaxed), first.generation);
    assert_eq!(scanner.generations[1].load(Ordering::Relaxed), second.generation);
    assert!(!tick(&mut scanner, true));
    assert_eq!(scanner.scans_started(), 2);
    scanner.clear();
    assert_eq!(scanner.card_status(), [CardStatus::Absent; 2]);
    assert_ne!(scanner.generations[0].load(Ordering::Relaxed), first.generation);
    assert_ne!(scanner.generations[1].load(Ordering::Relaxed), second.generation);
    // Reopen the same two cards before either old reply is delivered.
    // Even identical pixels must not let an old failure through.
    assert!(!tick(&mut scanner, true));
    for job in [first, second] {
        reply.send(ScanReply {
            fresh: None,
            card: job.card, generation: job.generation, outcome: Err(AffixIssue::NoTarget),
            pixels: job.pixels, timing: None,
        }).unwrap();
    }
    for track in &mut scanner.cards {
        track.opening.as_mut().unwrap().first_seen -= Duration::from_millis(30);
    }
    for i in 0..2 {
        assert!(!tick(&mut scanner, true));
        assert_eq!(scanner.card_status(), [CardStatus::Reading; 2]);
        assert!(scanner.cards.iter().all(|track| track.issue.is_none()));
        let ScanRequest::Read(job, _) = rx.try_recv().unwrap() else { panic!() };
        assert_eq!(job.card, i);
        assert_eq!(job.generation, scanner.cards[i].generation);
    }
    assert_eq!(scanner.scans_started(), 4);
}

#[test]
fn prepare_only_once_on_a_fresh_equipment_page_with_targets() {
    let mut scanner = AffixScanner::new(Path::new(""), false);
    let (tx, rx) = mpsc::sync_channel(2);
    scanner.request = tx; // No model, no assets required for this lifecycle test.
    let targets = [target("胸甲", "测试", &["生命上限"])];
    let frame = vec![0u8; 1024 * 576 * 4];
    let tick = |scanner: &mut AffixScanner, targets: &[GearAffixes], equipment, fresh| {
        scanner.update(&frame, (1024, 576), targets, equipment, 925, fresh, None)
    };
    assert!(!tick(&mut scanner, &[], true, true));
    assert!(!tick(&mut scanner, &targets, false, true));
    assert!(!tick(&mut scanner, &targets, true, false));
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    assert!(!tick(&mut scanner, &targets, true, true));
    assert!(matches!(rx.try_recv(), Ok(ScanRequest::Prepare)));
    assert!(!tick(&mut scanner, &targets, true, true));
    scanner.clear();
    assert!(!tick(&mut scanner, &targets, true, true));
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    assert_eq!(scanner.scans_started(), 0);
    assert_eq!(scanner.card_status(), [CardStatus::Absent; 2]);
}

#[test]
#[ignore = "requires packaged onnxruntime.dll beside the test executable"]
fn prepare_and_reenter_without_scanning_blank_frames() {
    let mut scanner = AffixScanner::new(Path::new("../../data"), true);
    let targets = [target("头盔", "路西昂之冠", &["点智力", "生命上限", "资源消耗减免"])];
    let mut image = image::open("../../test/fixtures/25cq-helm.png").unwrap().into_rgba8();
    for pixel in image.pixels_mut() { pixel.0.swap(0, 2); }
    let blank = vec![0u8; image.as_raw().len()];
    let size = (2560, 1600);
    for round in 1..=2 {
        scanner.update(&blank, size, &targets, true, 1930, true, None);
        assert_eq!(scanner.scans_started(), round - 1);
        assert_eq!(scanner.card_status(), [CardStatus::Absent; 2]);
        thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        let mut next = start;
        loop {
            let now = Instant::now();
            let fresh = now >= next;
            if fresh { next = now + Duration::from_millis(30); }
            scanner.update(image.as_raw(), size, &targets, true, 1930, fresh, Some(start));
            if let Some(trace) = scanner.take_scan_trace() {
                let view = scanner.views()[0].unwrap();
                assert_eq!(view.rows.len(), 3);
                assert_eq!(view.slot, "头盔");
                assert_eq!(trace["prewarm_ms"].is_number(), round == 1);
                assert_eq!(trace["current_generation"], true);
                assert_eq!(scanner.scans_started(), round);
                println!("PREPARE round={round} ready_ms={:.3} prewarm={} init={} queue={} ocr={}",
                    start.elapsed().as_secs_f64() * 1000.0, trace["prewarm_ms"], trace["startup_ms"],
                    trace["queue_ms"], trace["ocr_ms"]);
                break;
            }
            assert!(start.elapsed() < Duration::from_millis(1200), "{:?}", scanner.issue());
            thread::sleep(Duration::from_millis(2));
        }
        assert!(scanner.clear());
        assert!(scanner.views().iter().all(Option::is_none));
    }
}

#[test]
fn affix_vocabulary_resolves_exact_and_single_character_ocr_errors() {
    let known = AffixVocabulary::new(["生命上限", "冷却时间缩减", "护甲值"].into_iter());
    assert_eq!(known.resolve("生命上限"), Some("生命上限"));
    assert_eq!(known.resolve("生命土限"), Some("生命上限"));
    assert_eq!(known.resolve("生命限"), Some("生命上限"));
    assert_eq!(known.resolve("冷却时间时缩减"), Some("冷却时间缩减"));
    assert_eq!(known.resolve("护甲直"), Some("护甲值"));
    assert_eq!(known.resolve("+5.1% 冷却 时、问 缩咸"), Some("冷却时间缩减"));
    assert_eq!(known.resolve("+1,215 生 命 · 上 限"), Some("生命上限"));
}

#[test]
fn compressed_multipliers_require_a_number_and_unique_label() {
    let known = AffixVocabulary::new([
        "暴击伤害增倍", "易伤伤害增倍", "全伤害增倍", "物理伤害增倍", "暴击伤害",
    ].into_iter());
    for (text, expected) in [
        ("x23% 票击伤害增信 [13 - 25]%", "暴击伤害增倍"),
        ("×8.5% 攀击伤吉增倍", "暴击伤害增倍"),
        ("X45% 易伤伤套增倍", "易伤伤害增倍"),
        ("×19% 物理伤言增倍", "物理伤害增倍"),
        ("x12% 全伤害增借", "全伤害增倍"),
        ("+9% 暴击伤害", "暴击伤害"),
    ] {
        assert_eq!(known.resolve(text), Some(expected), "{text}");
    }
    for text in ["×19% 反击伤害增倍", "+19% 最击伤害增倍", "x19 最击伤害增倍",
                 "×% 最击伤害增倍", "19% 最击伤害增倍", "x19% 最击伤害", "x1..9% 最击伤害增倍",
                 "x19% 票击伤套增信", "x19% 物理伤害增幅", "x19% 暗影伤害增倍"] {
        assert_eq!(known.resolve(text), None, "{text}");
    }
    let overlap = AffixVocabulary::new(["暴击伤害增倍", "票击伤害增倍"].into_iter());
    assert_eq!(overlap.resolve("x23% 票击伤害增倍"), Some("票击伤害增倍"));
    assert_eq!(overlap.resolve("x23% 票击伤害增信"), None);
}

#[test]
fn multiplier_icons_do_not_extend_matching_into_losses() {
    let targets = [target("手套", "冷月", &["暴击伤害增倍", "物理伤害增倍", "全伤害增倍"])];
    let lines = [("冷月的回声", 20), ("先祖传奇手套", 39), ("820 物品强度", 53),
                 ("I。×8.5% 攀击伤吉增倍", 87), ("小x23% 物理伤言增倍", 103),
                 ("获得×19% 全伤害增信", 119), ("装备时损失属性", 135), ("×19% 全伤害增信", 151)]
        .map(|(text, y)| Line {
            text: text.into(), rect: RectI { x: 15, y, w: 120, h: 11 },
            number_x: (y >= 53).then_some(15),
        });
    let view = match_tooltip(&lines, &targets, 576).unwrap().unwrap();
    let view = match_rows(view, &targets[0], &lines, 576);
    assert_eq!(view.stats, [(0, "暴击伤害增倍".into(), false), (1, "物理伤害增倍".into(), false)]);
    assert_eq!(view.missing, ["全伤害增倍"]);
}

#[test]
fn affix_vocabulary_prefers_exact_competitors_and_rejects_ambiguity() {
    let known = AffixVocabulary::new(
        ["火焰伤害", "冰焰伤害", "火焰抗性", "护甲值", "力量", "近距离伤害"].into_iter(),
    );
    assert_eq!(known.resolve("冰焰伤害"), Some("冰焰伤害"));
    assert_eq!(known.resolve("火焰抗性"), Some("火焰抗性"));
    assert_eq!(known.resolve("光焰伤害"), None);
    assert_eq!(known.resolve("护甲力"), None);
    assert_eq!(known.resolve("增加药水容量"), None);
    assert_eq!(known.resolve("需要等级"), None);
    assert_eq!(known.resolve("远距离伤害"), None);
    assert_eq!(known.resolve("火焰总伤害"), None);
    assert_eq!(known.resolve("冰焰抗性"), None);

    let competing = AffixVocabulary::new(["冷却时间缩减", "冷却期间缩减"].into_iter());
    assert_eq!(competing.resolve("冷却间缩减"), None);
    assert_eq!(competing.resolve("冷却期间缩减"), Some("冷却期间缩减"));
    assert_eq!(competing.resolve("冷却时问增咸"), None);
}

#[test]
fn wrapped_unique_requires_two_aligned_title_rows() {
    let make = |text: &str, x, y, w, h| Line {
        text: text.into(), rect: RectI { x, y, w, h },
        number_x: text.contains("强度").then_some(x),
    };
    let title = |top: &str, x, y, width, height, tail: &str, tail_width, kind: &str, slot: &str| {
        let lines = [
            make(top, x, y, width, height), make(tail, 1443, 171, tail_width, 36),
            make(kind, 1446, 218, 156, 28), make("900物品强度", 1446, 253, 151, 28),
        ];
        match_tooltip(&lines, &[target(slot, "任意", &[])], 1440).unwrap().unwrap().title
    };
    let name = "勇武的乔里茨的獠";
    let kind = "先祖暗金头盔";
    assert_eq!(title(name, 1444, 131, 287, 36, "牙盔", 154, kind, "头盔"), "勇武的乔里茨的獠牙盔");
    for (first, x, y, width, height) in [
        ("已装备", 1444, 131, 287, 36), ("先祖暗金头盔", 1444, 131, 287, 36),
        ("装备时损失属性", 1444, 131, 287, 36), ("+120点力量", 1444, 131, 287, 36),
        (name, 1544, 131, 287, 36), (name, 1444, 79, 287, 36),
        (name, 1444, 131, 287, 20), (name, 1444, 131, 112, 36),
    ] {
        assert_eq!(title(first, x, y, width, height, "牙盔", 154, kind, "头盔"), "牙盔");
    }
    assert_eq!(title(name, 1444, 131, 287, 36, "牙盔", 154, "稀有头盔", "头盔"), "牙盔");
    assert_eq!(title("飘忽威胁之厄运胸", 1444, 131, 288, 36, "甲", 36, "传奇胸甲", "胸甲"),
        "飘忽威胁之厄运胸甲");
    assert_eq!(title("引导之长者钉锤", 1444, 131, 293, 38, "荟", 31, "先祖传奇双手锤(钝击)", "双手锤"),
        "引导之长者钉锤");

    let mythic = "先祖 神话暗金护符";
    let amulet = |tail, width, kind| title("摩洛克的跳动之", 1444, 131, 250, 36, tail, width, kind, "护符");
    assert_eq!(amulet("焰·*", 72, mythic), "摩洛克的跳动之焰");
    assert_eq!(amulet("焰·", 72, mythic), "摩洛克的跳动之焰");
    for (tail, width, kind) in [("焰·*", 72, "传奇护符"), ("焰·*", 72, "暗金护符"),
        ("焰·*", 120, mythic), ("X·*", 72, mythic), ("焰", 72, mythic), ("焰*", 72, mythic)] {
        assert_eq!(amulet(tail, width, kind), tail);
    }

    let sword = |tail: &str, kind: &str, x, aspect: &str| {
        let lines = [
            make("元素命运之皇家骨", 1644, 215, 289, 40), make(tail, x, 256, 40, 39),
            make(kind, 1647, 304, 150, 31), make("850物品强度", 1648, 339, 154, 28),
        ];
        match_tooltip(&lines, &[target("剑", aspect, &[])], 1440).unwrap().unwrap().title
    };
    let aspect = "元素命运之威能";
    let kind = "传奇剑(劈砍)";
    assert_eq!(sword("剑", kind, 1644, aspect), "元素命运之皇家骨剑");
    for (tail, kind, x, aspect) in [("荟", kind, 1644, aspect), ("斧", kind, 1644, aspect),
        ("剑", "稀有剑", 1644, aspect), ("剑", kind, 1654, aspect), ("剑", kind, 1644, "重击威能")] {
        assert_eq!(sword(tail, kind, x, aspect), "元素命运之皇家骨");
    }
}

#[test]
#[ignore = "requires packaged ORT and D4_IMPORT_EXPORT 25xA-5"]
fn wrapped_unique_star_recovers_the_name_but_not_a_different_guide_effect() {
    let root = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let s: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(root.join("25xA-5.json")).unwrap()).unwrap();
    let build = s.build.with_item_power();
    let variant = &build.variants[s.variant];
    let mut scanner = AffixScanner::new(Path::new("../../data"), false);
    scanner.set_build(&build, vec![]);
    for (file, title, power, guide, ys) in [
        ("we-amulet", "摩洛克的跳动之焰", 900, "赫马特之石", &[432, 575][..]),
        ("we-ring", "八重神像", 850, "丰饶符印", &[467]),
    ] {
        let path = format!("../../test/fixtures/gems/{file}.png");
        let mut image = image::open(path).unwrap().into_rgba8();
        for px in image.pixels_mut() { px.0.swap(0, 2); }
        scanner.clear();
        let start = Instant::now();
        loop {
            scanner.update(image.as_raw(), (2560, 1440), &variant.gear_affixes, true, 1992, true, None);
            if let [Some(v), None] = scanner.views() {
                assert_eq!(v.title, title);
                assert_eq!(v.item_power().unwrap().0, power);
                assert_eq!(variant.gear_affixes[v.target_index].name, guide);
                assert_eq!((v.stats.len(), v.rows.len()), (ys.len(), ys.len()));
                for &y in ys {
                    assert_eq!(v.rows.iter().filter(|r| (r.y..r.y + r.h).contains(&y)).count(), 1);
                }
                assert!(v.effect_details[0].starts_with(&format!("目标 {guide} ")));
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "{file} {:?}", scanner.card_status());
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

#[test]
#[ignore = "requires packaged ORT and a 25BM-5 desktop session containing variant 3"]
fn wrapped_unique_real_card_matches_only_its_own_effect() {
    let root = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let s: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(root.join("25BM-5.json")).unwrap()).unwrap();
    let b = s.build.with_item_power();
    let mut image = image::open("../../test/fixtures/equipment/eternal-helm.png").unwrap().into_rgba8();
    for px in image.pixels_mut() { px.0.swap(0, 2); }
    let size = (2560, 1440);
    let crop = CardLocator::default().find::<false>(image.as_raw(), size, 1992).unwrap().hovered;
    let mut job = empty_job(size.1);
    job.crop = crop;
    for y in crop.y..crop.y + crop.h {
        let i = (y as usize * size.0 + crop.x as usize) * 4;
        job.pixels.extend_from_slice(&image.as_raw()[i..i + 4 * crop.w as usize]);
    }
    let mut ocr = OcrWorker::start(Path::new("../../data/assets/ocr")).unwrap();
    for variant in [s.variant, 2] {
        job.targets = b.variants[variant].gear_affixes.clone();
        let input = ocr.read_crop(crop, size.1, &job.pixels, true).unwrap();
        let out = finish_scan(&job, input).unwrap().unwrap();
        let v = &out.views[0];
        assert_eq!(v.title, "勇武的乔里茨的獠牙盔");
        assert_eq!(v.item_power().unwrap().0, 900);
        assert!(out.stamp.matches(image.as_raw(), size, (0, 0)));
        let mut hidden = image.as_raw().to_vec();
        for y in 131..167 {
            hidden[(y * size.0 + 1444) * 4..(y * size.0 + 1731) * 4].fill(0);
        }
        assert!(!out.stamp.matches(&hidden, size, (0, 0)));
        if variant == 2 {
            assert_eq!(v.effect_details[0], "勇武的乔里茨的獠牙盔 47%  目录 40–50%");
            assert_eq!((v.stats.len(), v.rows.len()), (2, 7));
            for (row, y) in v.rows.iter().zip([610, 640, 673, 704, 733]) {
                assert!(row.y <= y && y < row.y + row.h);
                assert!(row.y + row.h <= 754);
            }
        } else {
            assert_eq!((v.stats.len(), v.rows.len()), (4, 4));
            assert!(v.rows.iter().all(|r| r.y + r.h <= 595));
        }
    }
}

#[test]
#[ignore = "requires packaged ORT and the six variants of D4_IMPORT_EXPORT 25BM"]
fn mythic_sword_range_needs_the_equipped_title_grade_and_cost() {
    let root = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let s: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(root.join("25BM-2.json")).unwrap()).unwrap();
    let build = s.build.with_item_power();
    let mut image = image::open("../../test/fixtures/equipment/eternal-flail.png").unwrap().into_rgba8();
    for px in image.pixels_mut() { px.0.swap(0, 2); }
    let size = (2560, 1440);
    let crop = CardLocator::default().find::<false>(image.as_raw(), size, 1783).unwrap().equipped.unwrap();
    let mut job = empty_job(size.1);
    job.card = 1;
    job.crop = crop;
    for y in crop.y..crop.y + crop.h {
        let i = (y as usize * size.0 + crop.x as usize) * 4;
        job.pixels.extend_from_slice(&image.as_raw()[i..i + 4 * crop.w as usize]);
    }
    let mut ocr = OcrWorker::start(Path::new("../../data/assets/ocr")).unwrap();
    let raw = ocr.read_crop(crop, size.1, &job.pixels, true).unwrap().unwrap();
    let rows = serde_json::to_value(&raw.lines).unwrap();
    assert_eq!(build.variants.len(), 6);
    for (i, variant) in build.variants.iter().enumerate() {
        job.targets = variant.gear_affixes.clone();
        let lines = serde_json::from_value(rows.clone()).unwrap();
        let out = finish_scan(&job, Some(OcrResponse { lines, timing: None })).unwrap().unwrap();
        assert!(out.stamp.matches(image.as_raw(), size, (0, 0)));
        if i == 0 {
            let mut hidden = image.as_raw().to_vec();
            for y in 753..781 {
                hidden[(y * size.0 + 753) * 4..(y * size.0 + 792) * 4].fill(0);
            }
            assert!(!out.stamp.matches(&hidden, size, (0, 0)));
            for (visible, wrong) in [("神话暗金", "暗金"), ("拉玛兰迪", "另一把剑"), ("损失7%", "损失6%")] {
                let mut lines: Vec<OcrLine> = serde_json::from_value(rows.clone()).unwrap();
                let line = lines.iter_mut().find(|l| l.text.contains(visible)).unwrap();
                line.text = line.text.replace(visible, wrong);
                let bad = finish_scan(&job, Some(OcrResponse { lines, timing: None })).unwrap().unwrap();
                assert!(!bad.views.is_empty());
                assert!(bad.views.iter().flat_map(|v| &v.rows).all(|r| r.y < 660 || r.y >= 784));
            }
        }
        let mut matches = 0;
        for v in &out.views {
            let (slot, item) = variant.gear_source(v.target_index).unwrap();
            let hit = slot == "13" && i < 4;
            if hit {
                assert_eq!(item["mythic"], true);
                assert_eq!(item["key"], "1HSword_Unique_Barb_101");
                assert_eq!(v.effect_details[0], "拉玛兰迪的杰作 0.65%  卡面 [0.46-0.65]%  目录 0.35–0.50%");
                matches += 1;
            }
            for y in [677, 707, 737, 767] {
                let painted = v.rows.iter().filter(|r| (r.y..r.y + r.h).contains(&y)).count();
                assert_eq!(painted, usize::from(hit), "{i} {slot} {y}");
            }
        }
        assert_eq!(matches, usize::from(i < 4));
        println!("25BM/{} equipped sword effects={matches}", i + 1);
    }
}

#[test]
fn compressed_weapon_headings_keep_the_slot_and_matching_body() {
    // Generated low-resolution headers. Both the rarity prefix and the
    // separator can vary independently of the equipment type.
    let targets = [
        target("剑", "夜色", &["点力量"]),
        target("双手剑", "长夜", &["点力量"]),
        target("双手锤", "晨风", &["点力量"]),
    ];
    for (heading, expected) in [
        ("先祖 神话暗全剑(劈砍)", 0),
        ("先祖晗金剑（劈砍）", 0),
        ("神话单金剑【劈砍】", 0),
        ("先祖传奇单手剑劈砍", 0),
        ("先祖传寄双手剑劈砍", 1),
        ("先祖传奇双手钉锤钝击", 2),
    ] {
        let lines = [("冷月的回声", 20), (heading, 39), ("820 物品强度", 53),
                     ("+146 点力量 [100 - 150]", 106), ("需要等级 55", 152)]
            .map(|(text, y)| Line {
                text: text.into(),
                rect: RectI { x: 15, y, w: 120, h: 11 },
                number_x: (y >= 53).then_some(15),
            });
        let view = match_tooltip(&lines, &targets, 576).unwrap().unwrap();
        assert_eq!(view.target_index, expected, "{heading}");
        let view = match_rows(view, &targets[expected], &lines, 576);
        assert!(view.weapon_type.as_ref().unwrap().matched());
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.stats, [(1, "点力量".to_owned(), false)]);
    }
}

#[test]
fn wrapped_weapon_damage_class_keeps_the_slot_but_not_a_subtype_match() {
    // Selected OCR spans from the 2560×1440 controller comparison in
    // b2e568a:docs/scene-equipment-review.md (original PNG SHA-256 50f8fbddb111ae5e…).
    let spans = || [
        ("嚣狂锋利长柄武器", 1120, 131, 288, 37),
        ("赫拉迪姆传奇长柄武器(劈", 1122, 178, 296, 30),
        ("砍)", 1123, 210, 37, 27),
        ("850物品强度", 1122, 242, 153, 30),
        ("+205武器伤害[187-312](-160)", 1155, 412, 364, 30),
        ("+280点力量+[250-298](-170)", 1156, 448, 352, 28),
        ("+3,596生命上限[3,052-3,660](", 1155, 483, 364, 29),
        ("-1,904)", 1153, 512, 83, 31),
        ("×20%物理伤害增倍[14- 20]%(", 1152, 548, 367, 28),
        ("+20%)", 1154, 576, 74, 32),
        ("装备时损失属性:", 1120, 762, 192, 30),
        ("×42%暴击伤害增倍", 1152, 796, 227, 27),
        ("+6.3%暴击几率", 1155, 827, 179, 27),
    ].map(|(text, x, y, w, h)| Line {
        text: text.into(), rect: RectI { x, y, w, h },
        number_x: text.contains(|c: char| c.is_ascii_digit()).then_some(x),
    });
    let lines = spans();
    let labels = ["点力量", "生命上限", "全伤害增倍", "暴击伤害增倍", "暴击几率（回火）"];
    let targets = [target("剑", "", &[]), target("双手剑", "", &labels), target("双手锤", "", &[])];
    let view = match_tooltip(&lines, &targets, 1440).unwrap().unwrap();
    assert_eq!(view.choices, [1]);
    assert_eq!(view.title, lines[0].text);
    assert_eq!(view.kind_rect, lines[1].rect);
    let weapon = view.weapon_type.as_ref().unwrap();
    assert_eq!((weapon.actual, weapon.expected), ("长柄武器", "双手剑"));
    assert!(!weapon.matched());
    assert!(view.rows.is_empty());
    let view = match_rows(view, &targets[1], &lines, 1440);
    assert_eq!(view.stats.iter().map(|s| s.1.as_str()).collect::<Vec<_>>(), ["点力量", "生命上限"]);
    assert_eq!(view.rows.len(), 2);
    // Neither half of the heading alone supplies the missing evidence.
    for missing in [1, 2] {
        let mut partial = Vec::from(spans());
        partial.remove(missing);
        assert!(matches!(match_tooltip(&partial, &targets, 1440), Err((AffixIssue::ReadFailed, _))));
    }
}

#[test]
fn plain_equipment_requires_the_full_repeated_header_and_power() {
    // Original OCR spans from the two sides of the rapid02 amulet comparison.
    let row = |s: &str, x, y, w, h| Line {
        text: s.into(), rect: RectI { x, y, w, h },
        number_x: s.contains(|c: char| c.is_ascii_digit()).then_some(x),
    };
    let title = row("护符", 1116, 222, 79, 44);
    let kind = row("护符", 1120, 272, 59, 32);
    let power = row("850物品强度", 1121, 308, 155, 29);
    let peer = row("传奇护符", 582, 312, 108, 32);
    let base = row("157所有抗性(-16.3%坚韧)", 1123, 372, 389, 32);
    assert!(plain_type(std::slice::from_ref(&title), &kind, &power, 1440));
    assert!(!plain_type(&[], &kind, &power, 1440));
    assert!(!plain_type(std::slice::from_ref(&peer), &kind, &power, 1440));
    assert!(!plain_type(std::slice::from_ref(&title), &kind, &base, 1440));
    let target = [target("护符", "", &[])];
    let lines = [title, kind, power, base];
    let view = match_tooltip(&lines, &target, 1440).unwrap().unwrap();
    assert_eq!(view.slot, "护符");
    assert!(!view.legendary && view.stats.is_empty());
    assert!(match_tooltip(&lines[1..], &target, 1440).is_err());
    assert!(matches!(match_tooltip(&lines, &[], 1440), Err((AffixIssue::NoTarget, _))));
}

#[test]
fn ambiguous_type_is_unknown_and_a_known_wrong_slot_wins_over_the_title() {
    let sword = [target("剑", "冷月", &[])];
    for heading in ["先祖神话暗金刮", "先祖传奇双手钉", "先祖未知剑", "先祖暗金单手双手剑"] {
        assert_eq!(target_choices(heading, "冷月", &sword), Err(AffixIssue::ReadFailed));
    }
    for heading in ["先祖暗全双手剑", "先祖传奇剑刃戟", "传奇双手钉锤钝击"] {
        assert_eq!(target_choices(heading, "冷月", &sword), Err(AffixIssue::NoTarget));
    }
    let gloves = [target("手套", "冰霜手套", &[])];
    assert_eq!(target_choices("稀有胸甲", "冰霜手套", &gloves), Err(AffixIssue::NoTarget));
}

#[test]
fn matches_single_hand_and_focus_targets_by_equipment_slot() {
    let targets = [
        target("锤", "威势威能", &["点意力"]),
        target("法器", "无底暗渊之威能", &["全伤害增倍"]),
    ];
    assert_eq!(target_choices("暗金剑", "挽歌", &targets), Ok(vec![0]));
    assert_eq!(
        target_choices("先祖神话暗金聚能器", "炼狱邪胎", &targets),
        Ok(vec![1])
    );
    assert_eq!(
        target_choices("礻且申话暗金聚能器", "炼狱邪胎", &targets),
        Ok(vec![1])
    );
    assert_eq!(target_choices("先祖神话聚能器", "炼狱邪胎", &targets), Ok(vec![1]));
    assert_eq!(target_choices("先祖传奇魔杖", "某魔杖", &targets), Ok(vec![0]));
    assert_eq!(
        target_choices("先祖传奇双手钉锤", "某双手锤", &targets),
        Err(AffixIssue::NoTarget)
    );
}

#[test]
fn aspect_names_cannot_reorder_equivalent_weapon_slots() {
    let targets = [
        target("剑", "路西昂之冠", &[]),
        target("剑", "主宰的威能", &[]),
        target("剑", "诅咒之触之威能", &[]),
        target("剑", "重击威能", &[]),
    ];
    for title in ["主宰长剑", "诅咒之触的长剑", "重击战刃", "古老的主宰长剑", "路西昂之冠"] {
        assert_eq!(target_choices("传奇剑", title, &targets), Ok(vec![0, 1, 2, 3]));
    }
    assert_eq!(aspect_prefix("路西昂之冠"), None);
    assert_eq!(aspect_prefix("的威能"), None);
}

#[test]
fn keeps_equivalent_weapon_slots_separate() {
    let mut targets = [
        target("剑", "左剑", &["生命上限"]),
        target("剑", "右剑", &["点意力"]),
    ];
    assert_eq!(
        target_choices("暗金剑", "未装备剑", &targets),
        Ok(vec![0, 1])
    );
    assert_eq!(target_choices("暗金剑", "右剑", &targets), Ok(vec![0, 1]));
    targets[1].name = targets[0].name.clone();
    assert_eq!(
        target_choices("暗金剑", "左剑", &targets),
        Ok(vec![0, 1])
    );
}

#[test]
fn cycles_cached_ring_rows_on_both_cards_without_a_new_scan() {
    let job = ScanJob {
        card: 0, generation: 0, crop: RectI { x: 0, y: 0, w: 350, h: 210 },
        height: 1152, pixels: vec![32; 350 * 210 * 4], timing: None,
        core: Vec::new(),
        vocabulary: Arc::default(),
        targets: vec![
            GearAffixes { item_power: Some(850), ..target("戒指一", "左戒", &["力量"]) },
            GearAffixes { item_power: Some(900), ..target("戒指二", "右戒", &["生命上限", "护甲值"]) },
        ],
    };
    let lines = [("测试戒指", 10), ("先祖传奇戒指", 42), ("900 物品强度", 70),
        ("+20力量", 100), ("+30生命上限", 125), ("需要等级", 155)]
        .map(|(text, y)| OcrLine { text: text.into(), x: 24, y, w: 112, h: 18 }).into_iter().collect();
    let result = finish_scan(&job, Some(OcrResponse { lines, timing: None })).unwrap().unwrap();
    let mut scanner = AffixScanner::new(Path::new("."), false);
    scanner.cards[1].views = result.views.clone();
    scanner.cards[1].views.reverse();
    scanner.cards[0].views = result.views;
    for expected in [0, 1, 0] {
        assert_eq!(scanner.card_status(), [
            CardStatus::Matched { hits: 1, total: expected + 1, uncertain: false }; 2
        ]);
        for view in scanner.views().into_iter().flatten() {
            assert_eq!(view.target_index, expected);
            assert_eq!(view.rows[0].y, [98, 123][expected]);
            assert_eq!(view.item_power(), Some((900, [850, 900][expected])));
            assert_eq!(view.power_matches(), expected == 1);
        }
        assert!(scanner.cycle_comparison());
    }
    let mut variant: crate::build_data::BuildVariant = serde_json::from_value(serde_json::json!({
        "name":"test", "totalPoints":0, "nodes":[],
    })).unwrap();
    variant.gear_affixes = job.targets.clone();
    let mut pixels = vec![0u8; 2560 * 1440 * 4];
    let inspect = |scanner: &mut AffixScanner, pixels: &[u8], alt, expected: Option<usize>| {
        scanner.select_live_slot(&variant, "Druid", &crate::paragon::Frame { width:2560, height:1440, pixels }, crate::scene::PanelInput::KeyboardMouse, alt);
        assert_eq!(scanner.views().map(|v| v.map(|v|v.target_index)), [expected;2]);
    };
    for alt in [false, true, false] {
        inspect(&mut scanner, &pixels, alt, Some(usize::from(alt)));
    }
    scanner.lone_worn = true;
    inspect(&mut scanner, &pixels, false, None);
    // An equipped second ring reverses the starting slot and releasing
    // Alt restores it. Neither transition submits another OCR request.
    for d in -3..=3 {
        for (dx,dy) in [(-42,12*d),(42,12*d),(8*d,61)] {
            let i = ((547+dy)*2560 + 2478 + dx) as usize*4;
            pixels[i..i+3].fill(255);
        }
    }
    for alt in [false,true,false] {
        inspect(&mut scanner, &pixels, alt, Some(usize::from(!alt)));
    }
    scanner.cards[0].views.retain(|view|view.target_index==1);
    inspect(&mut scanner, &pixels, true, None);
    assert_eq!(scanner.card_status()[0],CardStatus::NoTarget);
    assert_eq!(scanner.scans_started(),0);
    scanner.clear();
    assert!(!scanner.cycle_comparison());
    assert_eq!(scanner.scans_started(), 0);
}

fn chest_scan(crop: RectI, gear: GearAffixes, core: &[&str], body: &[&str]) -> ScanResult {
    let job = ScanJob {
        crop, pixels: vec![32; (crop.w * crop.h * 4) as usize],
        core: core.iter().map(|s| s.to_string()).collect(),
        targets: vec![gear],
        vocabulary: Arc::new(AffixVocabulary::new(["力量", "护甲值", "生命上限"].into_iter())),
        ..empty_job(1440)
    };
    let lines = ["测试胸甲", "先祖传奇胸甲", "900 物品强度"].into_iter()
        .chain(body.iter().copied()).enumerate().map(|(i, text)| OcrLine {
            text: text.into(), x: 32, y: 20 + i as i32 * 32, w: 180, h: 24,
        }).collect();
    finish_scan(&job, Some(OcrResponse { lines, timing: None })).unwrap().unwrap()
}

fn fury_scan(targets: Vec<GearAffixes>, slot: &str, card: usize) -> Vec<AffixView> {
    let crop = RectI { x: 0, y: 0, w: 470, h: 320 };
    let job = ScanJob {
        card, crop, pixels: vec![32; (crop.w * crop.h * 4) as usize],
        core: vec!["怒气回复".into()], targets,
        ..empty_job(1440)
    };
    let lines = [format!("测试{slot}"), format!("先祖传奇{slot}"), "900 物品强度".into(),
        "+3 怒气回复".into(), "+123 生命上限".into(), "需要等级 60".into()]
        .into_iter().enumerate().map(|(i, text)| OcrLine {
            text, x: 32, y: 20 + i as i32 * 32, w: 180, h: 24,
        }).collect();
    finish_scan(&job, Some(OcrResponse { lines, timing: None })).unwrap().unwrap().views
}

#[test]
fn core_requires_current_slot_target_on_both_cards() {
    let gear = vec![
        target("裤子", "任意", &["怒气回复"]),
        target("靴子", "任意", &["怒气回复"]),
        target("胸甲", "任意", &["生命上限"]),
        target("头盔", "任意", &[]),
        target("戒指一", "任意", &["生命上限"]),
        target("戒指二", "任意", &["怒气回复"]),
    ];
    for card in 0..=1 {
        for slot in ["裤子", "靴子", "胸甲", "头盔", "戒指"] {
            let views = fury_scan(gear.clone(), slot, card);
            assert_eq!(views.len(), if slot == "戒指" { 2 } else { 1 });
            for view in views {
                let expected = match gear[view.target_index].slot.as_str() {
                    "裤子" | "靴子" | "戒指二" => vec![(0, "怒气回复".into(), true)],
                    "胸甲" | "戒指一" => vec![(0, "生命上限".into(), false)],
                    "头盔" => vec![],
                    _ => unreachable!(),
                };
                assert_eq!(view.stats, expected, "{slot} card {card}");
                assert_eq!(view.rows.len(), expected.len());
            }
        }
    }
}

#[test]
#[ignore = "requires the six variants in D4_IMPORT_EXPORT/25BM-5.json"]
fn fury_core_follows_exported_variant() {
    let root = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let selection: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(root.join("25BM-5.json")).unwrap()).unwrap();
    assert_eq!(selection.build.variants.len(), 6);
    for (i, variant) in selection.build.variants.iter().enumerate() {
        for slot in ["头盔", "胸甲", "手套", "裤子", "靴子", "护符"] {
            let expected = match slot {
                "裤子" => true,
                "靴子" => i != 3,
                "胸甲" => matches!(i, 1 | 2 | 4),
                _ => false,
            };
            for card in 0..=1 {
                let views = fury_scan(variant.gear_affixes.clone(), slot, card);
                assert_eq!(views.len(), 1, "{i} {slot}");
                let stats = &views[0].stats;
                assert_eq!(stats.iter().any(|(_, n, _)| n == "怒气回复"), expected, "{i} {slot}");
                assert_eq!(stats.iter().filter(|(_, _, c)| *c).count(), usize::from(expected));
            }
        }
    }
}

#[test]
#[ignore = "requires packaged ORT and D4_IMPORT_EXPORT/25BM-5.json"]
fn fury_core_on_real_chest_pair_changes_with_variant() {
    let root = std::path::PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let selection: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(root.join("25BM-5.json")).unwrap()).unwrap();
    let mut image = image::open("../../test/fixtures/equipment/chest-leg.png").unwrap().into_rgba8();
    for pixel in image.pixels_mut() { pixel.0.swap(0, 2); }
    let (w, h) = (image.width() as usize, image.height() as usize);
    let cards = CardLocator::default().find::<false>(&image, (w, h), 1945).unwrap();
    let mut ocr = OcrWorker::start(Path::new("../../data/assets/ocr")).unwrap();
    for (card, crop) in [cards.hovered, cards.equipped.unwrap()].into_iter().enumerate() {
        let mut job = ScanJob { card, crop, core: vec!["怒气回复".into()], ..empty_job(h) };
        for y in crop.y..crop.y + crop.h {
            let start = (y as usize * w + crop.x as usize) * 4;
            job.pixels.extend_from_slice(&image.as_raw()[start..start + crop.w as usize * 4]);
        }
        let raw = ocr.read_crop(crop, h, &job.pixels, true).unwrap().unwrap();
        for (i, variant) in selection.build.variants.iter().enumerate() {
            job.targets = variant.gear_affixes.clone();
            let response = OcrResponse { lines: raw.lines.clone(), timing: None };
            let result = finish_scan(&job, Some(response)).unwrap().unwrap();
            let view = &result.views[0];
            assert_eq!(job.targets[view.target_index].slot, "胸甲");
            let fury = view.stats.iter().find(|(_, name, _)| name == "怒气回复");
            assert_eq!(fury.map(|(_, _, core)| *core), matches!(i, 1 | 2 | 4).then_some(true),
                "card={card} variant={i} stats={:?}", view.stats);
        }
    }
}

#[test]
fn item_power_needs_its_own_label_and_is_never_an_affix_or_threshold() {
    assert_eq!(read_item_power(" 850 物品强度 "), Some(850));
    for invalid in ["900 物品度", "900 护甲值", "物品强度", "900/850 物品强度",
        "9 00 物品强度", "900物品强度+25", "+900物品强度", "0物品强度"] {
        assert_eq!(read_item_power(invalid), None, "{invalid}");
    }
    let scan = |power| {
        let crop = RectI { x: 0, y: 0, w: 470, h: 320 };
        let gear = GearAffixes { item_power: power, ..target("胸甲", "任意", &[]) };
        chest_scan(crop, gear, &[], &["1,000 护甲值", "需要等级 60"]).views.remove(0)
    };
    let legacy = scan(None);
    assert_eq!(legacy.item_power(), None);
    assert_eq!(legacy.power_marker(1.25), None);
    for power in [850, 901] {
        let v = scan(Some(power));
        assert_eq!(v.item_power(), Some((900, power)));
        assert_eq!(v.power_marker(1.25), None);
    }
    let mut view = scan(Some(900));
    assert_eq!(view.status(), CardStatus::MarkedOnly);
    assert!(view.rows.is_empty() && view.stats.is_empty() && view.total == 0);
    let stripe = view.power_marker(1.25).unwrap();
    assert!(stripe.x + stripe.w < 32 && stripe.y >= 84 && stripe.y + stripe.h <= 108);
    view.translate((47, 51));
    assert_eq!(view.power_marker(1.25), Some(translated(stripe, (47, 51))));
}

#[test]
fn one_row_shared_by_core_and_build_gets_one_core_mark_per_occurrence() {
    let scan = |body: &[&str]| {
        let crop = RectI { x: 0, y: 0, w: 470, h: 320 };
        let gear = target("胸甲", "任意", &["护甲值", "护甲值（回火）", "生命上限"]);
        chest_scan(crop, gear, &["护甲值", "护甲值（回火）"], body).views.remove(0)
    };
    let one = scan(&["+1531 护甲值", "+1813 生命上限", "需要等级 60"]);
    assert_eq!(one.rows.len(), 2);
    assert_eq!(one.stats, [(0, "护甲值".into(), true), (1, "生命上限".into(), false)]);
    assert_eq!(one.status(), CardStatus::Matched { hits: 2, total: 3, uncertain: false });
    assert!(one.missing_is_known());
    assert_eq!(one.missing, ["护甲值（回火）"]);

    let two = scan(&["+1531 护甲值", "+1813 生命上限", "+2500 护甲值", "需要等级 60"]);
    assert_eq!(two.rows.len(), 3);
    assert_eq!(two.rows[..2], one.rows);
    assert!(two.rows[2].y > two.rows[1].y);
    assert_eq!(two.stats, [
        (0, "护甲值".into(), true), (1, "生命上限".into(), false), (2, "护甲值".into(), true),
    ]);
    assert_eq!(two.status(), CardStatus::Matched { hits: 3, total: 3, uncertain: false });
    assert!(two.missing_is_known() && two.missing.is_empty());
}

#[test]
fn zero_hits_need_numeric_affix_evidence_footer_and_resolved_targets() {
    let crop = RectI { x: 0, y: 0, w: 470, h: 320 };
    let gear = target("胸甲", "任意", &["生命上限"]);
    let scan = |gear, core: &[&str], body: &[&str]| {
        chest_scan(crop, gear, core, body).views.remove(0)
    };
    for body in [
        &["需要等级 60"][..],
        &["2,805 护甲值", "装备时损失属性", "+123 生命上限"],
        &["已刻印：你的护甲值提高", "耐久度"],
        &["+12 未知属性", "需要等级 60"],
        &["+ 力量", "需要等级 60"],
        &["+15 力量"],
    ] {
        let view = scan(gear.clone(), &[], body);
        assert!(view.rows.is_empty() && view.stats.is_empty(), "{body:?}");
        assert_eq!(view.status(), CardStatus::Unknown, "{body:?}");
        assert!(!view.missing_is_known());
    }
    let body = ["+15 力量", "需要等级 60"];
    let no_match = scan(gear.clone(), &[], &body);
    assert!(no_match.rows.is_empty() && no_match.stats.is_empty());
    assert_eq!(no_match.missing, ["生命上限"]);
    assert!(no_match.missing_is_known());
    assert_eq!(no_match.status(), CardStatus::NoMatch);
    let core = scan(gear.clone(), &["力量"], &body);
    assert_eq!(core.status(), CardStatus::NoMatch);
    assert!(core.rows.is_empty() && core.stats.is_empty());
    assert_eq!(core.missing, ["生命上限"]);
    let empty = scan(target("胸甲", "任意", &[]), &[], &body);
    assert_eq!(empty.status(), CardStatus::NoMatch);
    assert!(!empty.missing_is_known());
    let cut = scan(gear.clone(), &[], &["+100 生命上限"]);
    assert_eq!(cut.status(), CardStatus::Matched { hits: 1, total: 1, uncertain: true });
    let partial = GearAffixes { unresolved: 1, ..gear };
    let unresolved = scan(partial.clone(), &[], &body);
    assert!(unresolved.rows.is_empty() && !unresolved.missing_is_known());
    assert_eq!(unresolved.status(), CardStatus::Unknown);
    let hit = scan(partial, &[], &["+100 生命上限", "需要等级 60"]);
    assert_eq!(hit.status(), CardStatus::Matched { hits: 1, total: 2, uncertain: true });
    assert!(!hit.missing_is_known());
}

#[test]
fn core_edits_retire_both_cards_but_identical_refreshes_keep_them() {
    let build: BuildData = serde_json::from_value(serde_json::json!({
        "bd":"test","title":"test","variants":[
            {"name":"a","totalPoints":0,"nodes":[],"gearAffixes":[{"slot":"裤子","name":"任意","labels":["点力量"],"unresolved":0}]},
            {"name":"b","totalPoints":0,"nodes":[]}
        ]
    })).unwrap();
    let mut scanner = AffixScanner::new(Path::new("."), false);
    assert!(scanner.apply_selection(&build, 0, vec![], true));
    let vocabulary = scanner.vocabulary.clone();
    assert_eq!(vocabulary.sockets.len(), 1);
    let size = (1024, 576);
    let frame = vec![32; size.0 * size.1 * 4];
    let now = Instant::now();
    for (i, track) in scanner.cards.iter_mut().enumerate() {
        let bounds = RectI { x: 30 + i as i32 * 410, y: 20, w: 350, h: 210 };
        track.observe(&frame, size, Some(bounds), false, now);
    }
    let generation = scanner.cards.each_ref().map(|track| track.generation);
    scanner.in_flight = Some((0, generation[0]));
    scanner.queued_equipped = Some(generation[1]);
    scanner.publish_generations();
    assert!(!scanner.apply_selection(&build, 0, vec![], false));
    assert!(Arc::ptr_eq(&vocabulary, &scanner.vocabulary));
    assert_eq!(scanner.card_status(), [CardStatus::Reading; 2]);
    assert_eq!(scanner.cards.each_ref().map(|track| track.generation), generation);
    assert_eq!(scanner.queued_equipped, Some(generation[1]));
    let core = vec!["点力量".to_owned()];
    assert!(scanner.apply_selection(&build, 0, core.clone(), false));
    assert_eq!(scanner.vocabulary.sockets.len(), 1);
    assert!(!scanner.apply_selection(&build, 0, core.clone(), false));
    assert_eq!(scanner.card_status(), [CardStatus::Absent; 2]);
    for (i, old) in generation.into_iter().enumerate() {
        assert_ne!(scanner.generations[i].load(Ordering::Relaxed), old);
    }
    assert_eq!(scanner.scans_started(), 0);
    assert!(scanner.apply_selection(&build, 1, core.clone(), true));
    assert!(scanner.vocabulary.sockets.is_empty());
    assert!(scanner.apply_selection(&build, 0, core, true));
    assert_eq!(scanner.vocabulary.sockets.len(), 1);
}

#[test]
fn comparison_reports_each_card_as_its_scan_finishes_and_withdraws_it_on_loss() {
    // Run 1, step 1 in equipment-live-runs.jsonl. Reuse crop bounds and reply
    // order with synthetic OCR lines, including the focused card's zero hits.
    let focus = RectI { x: 1425, y: 300, w: 543, h: 1117 };
    let worn = RectI { x: 877, y: 210, w: 551, h: 855 };
    let size = (2048, 1440);
    let frame = vec![32; size.0 * size.1 * 4];
    let gear = target("胸甲", "任意", &["生命上限", "护甲值"]);
    let mut scanner = AffixScanner::new(Path::new("."), false);
    let now = Instant::now();
    assert_eq!(scanner.card_status(), [CardStatus::Absent; 2]);
    for (track, bounds) in scanner.cards.iter_mut().zip([focus, worn]) {
        track.observe(&frame, size, Some(bounds), false, now);
    }
    assert_eq!(scanner.card_status(), [CardStatus::Reading; 2]);
    assert_eq!(scanner.card_bounds(), [Some(focus), Some(worn)]);
    let first = chest_scan(focus, gear.clone(), &[], &["+15 力量", "需要等级 60"]);
    assert!(scanner.cards[0].apply_scan(Ok(Some(first)), &frame, size, now));
    assert_eq!(scanner.card_status(), [CardStatus::NoMatch, CardStatus::Reading]);
    let next = chest_scan(worn, gear, &[], &["+100 生命上限", "+215 护甲值", "耐久度"]);
    assert!(scanner.cards[1].apply_scan(Ok(Some(next)), &frame, size, now));
    let matched = CardStatus::Matched { hits: 2, total: 2, uncertain: false };
    assert_eq!(scanner.card_status(), [CardStatus::NoMatch, matched]);
    assert_eq!(scanner.card_bounds(), [Some(focus), Some(worn)]);
    scanner.cards[0].observe(&frame, size, None, false, now);
    assert_eq!(scanner.card_status(), [CardStatus::Absent, matched]);
    assert_eq!(scanner.card_bounds(), [None, Some(worn)]);
    scanner.cards[0].observe(&frame, size, Some(focus), false, now);
    let wrong = chest_scan(focus, target("头盔", "任意", &["力量"]), &[], &[]);
    assert!(scanner.cards[0].apply_scan(Ok(Some(wrong)), &frame, size, now));
    assert_eq!(scanner.card_status(), [CardStatus::NoTarget, matched]);
    assert_eq!(scanner.issue(), Some(AffixIssue::NoTarget));
    scanner.clear();
    assert_eq!(scanner.card_status(), [CardStatus::Absent; 2]);
    assert_eq!(scanner.card_bounds(), [None; 2]);
}

#[test]
fn one_tick_applies_both_ready_cards_and_preserves_trace_order() {
    let size = (2048, 1440);
    let frame = vec![32; size.0 * size.1 * 4];
    let gear = target("胸甲", "任意", &["生命上限"]);
    let mut scanner = AffixScanner::new(Path::new("."), true);
    let (reply, response) = mpsc::channel();
    scanner.response = response;
    let now = Instant::now();
    for (card, x) in [1425, 877].into_iter().enumerate() {
        let bounds = RectI { x, y: 300, w: 543, h: 1117 };
        let track = &mut scanner.cards[card];
        track.observe(&frame, size, Some(bounds), false, now);
        let scan = chest_scan(bounds, gear.clone(), &[], &["+100 生命上限", "耐久度"]);
        reply.send(ScanReply {
            fresh: None,
            card, generation: track.generation, pixels: Vec::new(), outcome: Ok(Some(scan)),
            timing: Some((now, serde_json::json!({"card":card}))),
        }).unwrap();
    }
    scanner.in_flight = Some((0, scanner.cards[0].generation));
    scanner.queued_equipped = Some(scanner.cards[1].generation);
    assert!(scanner.update(&frame, size, &[gear], true, 1990, false, None));
    assert!(scanner.in_flight.is_none() && scanner.queued_equipped.is_none());
    assert!(scanner.views().iter().all(Option::is_some));
    for card in 0..2 {
        let trace = scanner.take_scan_trace().unwrap();
        assert_eq!(trace["card"], card);
        assert_eq!(trace["changed"], true);
    }
    assert!(scanner.take_scan_trace().is_none());
}

#[test]
fn exhausted_retries_stop_reading_even_after_a_stamp_rejection() {
    let size = (600, 360);
    let frame = vec![32; size.0 * size.1 * 4];
    let bounds = RectI { x: 0, y: 0, w: 470, h: 320 };
    let now = Instant::now();
    let mut scanner = AffixScanner::new(Path::new("."), false);
    for track in &mut scanner.cards {
        track.observe(&frame, size, Some(bounds), false, now);
        track.opening.as_mut().unwrap().attempts = 1;
        assert!(!track.apply_scan(Err(AffixIssue::ReadFailed), &frame, size, now));
    }
    assert_eq!(scanner.card_status(), [CardStatus::Reading; 2]);
    for track in &mut scanner.cards {
        track.opening.as_mut().unwrap().attempts = MAX_ATTEMPTS;
    }
    assert!(scanner.cards[0].apply_scan(Err(AffixIssue::ReadFailed), &frame, size, now));
    scanner.in_flight = Some((1, scanner.cards[1].generation));
    assert_eq!(scanner.card_status(), [CardStatus::Unknown, CardStatus::Reading]);
    let rejected = ScanResult {
        stamp: TextStamp { source: bounds, regions: Vec::new() },
        views: Vec::new(), issue: Some(AffixIssue::NoTarget),
    };
    scanner.in_flight = None;
    assert!(!scanner.cards[1].apply_scan(Ok(Some(rejected)), &frame, size, now));
    assert!(scanner.cards[1].issue.is_none());
    assert_eq!(scanner.card_status(), [CardStatus::Unknown; 2]);
    scanner.cards[1].observe(&frame, size, None, false, now);
    assert_eq!(scanner.card_status(), [CardStatus::Unknown, CardStatus::Absent]);
    assert_eq!(scanner.card_bounds(), [Some(bounds), None]);
}

#[test]
fn reports_an_issue_only_when_there_is_equipment_tooltip_evidence() {
    let lines =
        [("试炼戒指", 10), ("先祖传奇戒指", 42), ("850 物品强度", 70)].map(|(text, y)| Line {
            text: text.into(),
            rect: RectI {
                x: 100,
                y,
                w: 140,
                h: 20,
            },
            number_x: (y == 70).then_some(100),
        });
    let targets = [
        target("戒指一", "左戒指", &[]),
        target("戒指二", "右戒指", &[]),
    ];
    assert!(matches!(
        match_tooltip(&lines[..1], &targets, 1152),
        Ok(None)
    ));
    assert!(matches!(
        match_tooltip(&lines[2..], &targets, 1152),
        Err((AffixIssue::ReadFailed, _))
    ));
    assert_eq!(match_tooltip(&lines, &targets, 1152).unwrap().unwrap().choices, vec![0, 1]);
    assert!(matches!(
        match_tooltip(&lines, &[], 1152),
        Err((AffixIssue::NoTarget, _))
    ));
}

#[test]
fn marks_matching_weapon_type_even_without_ordinary_affixes() {
    let samples = [
        ("食尸鬼军团", 10),
        ("★", 42),
        ("稀有双手钉锤", 80),
        ("850 物品强度", 108),
    ];
    let lines = samples.map(|(text, y)| Line {
        text: text.into(),
        rect: RectI {
            x: 100,
            y,
            w: 140,
            h: 20,
        },
        number_x: (y == 108).then_some(100),
    });
    let targets = [target("双手锤", "威势威能", &[])];
    let view = match_tooltip(&lines, &targets, 1152).unwrap().unwrap();
    let view = match_rows(view, &targets[0], &lines, 1152);
    assert_eq!(view.title, "食尸鬼军团");
    assert_eq!(view.slot, "双手钉锤");
    assert_eq!(view.status(), CardStatus::MarkedOnly);
    assert!(view.weapon_type.unwrap().matched());
    assert_eq!(view.total, 0);
    assert_eq!(view.rows, [mark_row(100, lines[2].rect, 1152)]);
}

#[test]
fn different_weapon_type_still_matches_ordinary_affixes_in_the_same_slot() {
    let samples = [
        ("挽歌", 10, 100, None),
        ("暗金剑", 42, 100, None),
        ("850 物品强度", 70, 100, Some(100)),
        ("+177 点意力", 105, 125, Some(125)),
    ];
    let lines = samples.map(|(text, y, x, number_x)| Line {
        text: text.into(),
        rect: RectI {
            x,
            y,
            w: 140,
            h: 20,
        },
        number_x,
    });
    let targets = [target("锤", "威势威能", &["点意力"])];
    let view = match_tooltip(&lines, &targets, 1152).unwrap().unwrap();
    let view = match_rows(view, &targets[0], &lines, 1152);
    let check = view.weapon_type.unwrap();
    assert_eq!((check.expected, check.actual), ("钉锤", "剑"));
    assert!(!check.matched());
    assert_eq!(view.rows, [mark_row(100, lines[3].rect, 1152)]);
}

#[test]
fn inventory_jump_cancels_old_card_without_delaying_small_moves() {
    let start = Instant::now();
    let mut hover = BagHover::default();
    let cell = |x, y| rune_item::bag_cells((2560, 1440), x, Some(y)).next();
    assert!(!hover.moved(cell(2387, 1230), start, false));
    assert!(!hover.moved(cell(2391, 1235), start, true));
    assert!(hover.resume.is_none());
    assert!(hover.moved(cell(2462, 1016), start, true));
    assert!(!hover.moved(cell(2461, 1018), start + Duration::from_millis(35), false));
    assert_eq!(hover.resume, Some(start + Duration::from_millis(70)));
    assert!(hover.moved(cell(2387, 1016), start + Duration::from_millis(80), false));
}

#[test]
fn frozen_bag_tooltip_cannot_reopen_on_the_next_cell_after_the_rail_delay() {
    let size = (2560, 1440);
    let mut frame = vec![32; size.0 * size.1 * 4];
    paint_rail_replay_text(&mut frame, size.0, 1700);
    let bounds = RectI { x: 1650, y: 191, w: 532, h: 1181 };
    let row = RectI { x: 1695, y: 296, w: 140, h: 24 };
    let mut scanner = AffixScanner::new(Path::new("."), false);
    scanner.set_inventory_y(1013);
    let start = Instant::now();
    let origin = rune_item::bag_cells(size, 2243, Some(1013)).next();
    let next = rune_item::bag_cells(size, 2462, Some(1013)).next();
    assert!(!scanner.bag_hover.moved(origin, start, false));
    assert!(scanner.bag_hover.accepts_frame(&frame, size, start));
    let track = &mut scanner.cards[0];
    track.observe(&frame, size, Some(bounds), false, start);
    let reply = rail_replay_result(&frame, size, bounds, row, "胸甲");
    assert!(track.apply_scan(reply, &frame, size, start));
    let targets = [target("胸甲", "测试", &["生命上限"])];
    assert!(!scanner.update(&frame, size, &targets, true, 2243, false, None));
    assert!(scanner.update(&frame, size, &targets, true, 2462, false, None));
    assert!(scanner.views()[0].is_none());
    let hover = &mut scanner.bag_hover;
    let resume = hover.resume.unwrap();
    let previous = hover.previous.clone();
    for ms in [30, 55, 82, 155] {
        assert!(!hover.accepts_frame(&frame, size, resume + Duration::from_millis(ms)));
    }
    let (x, y) = origin.unwrap();
    let paint_rim = |frame: &mut [u8], value| {
        for dx in -36_i32..=36 {
            for dy in -53_i32..=53 {
                if dx.abs() == 36 || dy.abs() == 53 {
                    let i = ((y + dy) as usize * size.0 + (x + dx) as usize) * 4;
                    frame[i..i + 4].fill(value);
                }
            }
        }
    };
    paint_rim(&mut frame, 235);
    assert!(!hover.accepts_frame(&frame, size, resume + Duration::from_secs(3)));
    paint_rim(&mut frame, 32);
    assert!(hover.accepts_frame(&frame, size, resume + Duration::from_secs(4)));
    hover.previous = previous.clone();
    // Even a brief disappearance inside the rail delay releases a duplicate.
    assert!(!hover.accepts_frame(&vec![32; frame.len()], size, resume - Duration::from_millis(10)));
    assert!(hover.accepts_frame(&frame, size, resume));
    hover.previous = previous;
    assert!(hover.moved(origin, resume, false));
    assert!(hover.accepts_frame(&frame, size, hover.resume.unwrap()));
    assert_ne!(origin, next);
}

#[test]
fn opening_uses_fresh_stable_text_and_caps_attempts() {
    let bounds = RectI { x: 0, y: 0, w: 80, h: 100 };
    let size = (80, 100);
    let since = Instant::now();
    let mut frame = vec![30; size.0 * size.1 * 4];
    let mut card = OpeningCard::new(&frame, size, bounds, since);
    assert!(!card.can_scan(since));
    for y in [22, 38, 54] {
        for x in (10..44).step_by(3) {
            frame[(y * size.0 + x) * 4..][..3].fill(235);
        }
    }
    let seen = since + Duration::from_millis(16);
    card.observe(&frame, size, bounds, seen);
    assert!(!card.can_scan(seen));
    let stable = since + Duration::from_millis(32);
    card.observe(&frame, size, bounds, stable);
    assert!(card.can_scan(stable));
    card.attempts = 2;
    assert!(!card.can_scan(stable + Duration::from_secs(1)));
}

#[test]
fn stationary_rails_ignore_stash_jitter_but_follow_a_new_slot() {
    let old = RectI { x: 735, y: 91, w: 536, h: 900 };
    let jitter = RectI { x: 720, w: 579, h: 920, ..old };
    assert_eq!(steady_rails(old, jitter, true, 1440), RectI { h: 920, ..old });
    assert_eq!(steady_rails(old, jitter, false, 1440), jitter);
    let other = RectI { x: 809, ..old };
    assert_eq!(steady_rails(old, other, true, 1440), other);
}

#[test]
fn opening_keeps_a_verified_card_when_the_upper_rail_fragments() {
    let bounds = RectI { x: 1395, y: 285, w: 540, h: 896 };
    let size = (2048, 1440);
    let frame = vec![32; size.0 * size.1 * 4];
    let now = Instant::now();
    let mut opening = OpeningCard::new(&frame, size, bounds, now);
    assert!(opening.observe(&frame, size, RectI { y: 386, h: 795, ..bounds }, now));
    assert!(!opening.observe(&frame, size, translated(bounds, (0, 240)), now));
    assert!(!opening.observe(&frame, size, translated(bounds, (68, 101)), now));
}

fn paint_rail_replay_text(frame: &mut [u8], width: usize, left: usize) {
    for y in [301, 361, 411, 471, 531, 591] {
        for x in (left..left + 220).step_by(11) {
            for dy in 0..12 {
                let i = ((y + dy) * width + x) * 4;
                frame[i..i + 8].fill(235);
            }
        }
    }
}

fn rail_replay_result(
    frame: &[u8], size: (usize, usize), bounds: RectI, row: RectI, title: &str,
) -> ScanOutcome {
    let stamp = content_stamp(frame, size.0, size.1, row, size.1);
    let view = AffixView {
        slot: "手套".into(), title: title.into(), rows: vec![row],
        prism_rows: Vec::new(),
        stats: Vec::new(), weapon_type: None, missing: Vec::new(), unresolved: 0,
        rolls: Vec::new(),
        changes: Vec::new(),
        traits: traits::Observed::default(),
        effect_details: Vec::new(), talisman_slot: None,
        sockets: sockets::Hints::default(),
        power_line: None, power_target: None,
        total: 1, card: bounds, target_index: 0, choices: vec![0], compare_key: None, kind_rect: row,
        title_rect: row, legendary: true, complete: true, has_affix_body: true, header: row,
    };
    Ok(Some(ScanResult {
        stamp: TextStamp { source: bounds, regions: vec![(row, stamp)] },
        views: vec![view], issue: None,
    }))
}

#[test]
fn bag_preview_needs_a_fresh_matching_frame_before_delivery() {
    let size = (2560, 1440);
    let mut frame = vec![32; size.0 * size.1 * 4];
    paint_rail_replay_text(&mut frame, size.0, 1450);
    let bounds = RectI { x: 1402, y: 78, w: 533, h: 1065 };
    let row = RectI { x: 1444, y: 296, w: 140, h: 24 };
    let now = Instant::now();
    let later = now + Duration::from_millis(20);
    let start = || {
        let mut track = CardTrack::default();
        track.observe(&frame, size, Some(bounds), false, now);
        let card = track.opening.as_mut().unwrap();
        assert_eq!(card.sample.white, 4);
        card.preview = true;
        card.submitted = Some(card.sample.clone());
        card.attempts = 1;
        track
    };
    let reply = || rail_replay_result(&frame, size, bounds, row, "手套");
    let mut early = start();
    assert!(!early.apply_scan(reply(), &frame, size, later));
    assert!(early.views.is_empty());
    assert_eq!(early.opening.unwrap().attempts, 0);

    let mut resized = start();
    let generation = resized.generation;
    resized.observe(&frame, size, Some(RectI { h: bounds.h + 4, ..bounds }), false, later);
    assert_ne!(generation, resized.generation);
    assert_eq!(resized.opening.as_ref().unwrap().attempts, 0);
    let mut scanner = AffixScanner::new(Path::new("."), false);
    scanner.cards[0] = resized;
    let opening = scanner.cards[0].opening.as_mut().unwrap();
    opening.stable = true;
    opening.retry_at = now;
    scanner.in_flight = Some((0, generation));
    assert_eq!(scanner.hovered_card_ocr_ready(now), Some(false));
    scanner.in_flight = None;
    assert_eq!(scanner.hovered_card_ocr_ready(now), Some(true));

    let mut changed = start();
    let blank = vec![32; frame.len()];
    changed.observe(&blank, size, Some(bounds), false, later);
    assert_ne!(generation, changed.generation);

    let mut matched = start();
    matched.observe(&frame, size, Some(bounds), false, later);
    assert_eq!(generation, matched.generation);
    assert!(matched.apply_scan(reply(), &frame, size, later));
    assert_eq!(matched.views.len(), 1);
}

#[test]
fn first_new_frame_can_revoke_just_delivered_text_before_next_rail_search() {
    let size = (2560, 1440);
    let mut frame = vec![32; size.0 * size.1 * 4];
    paint_rail_replay_text(&mut frame, size.0, 1450);
    let mut scanner = AffixScanner::new(Path::new("."), false);
    let bounds = RectI { x: 1402, y: 78, w: 533, h: 1065 };
    let row = RectI { x: 1444, y: 296, w: 140, h: 24 };
    let now = Instant::now();
    let track = &mut scanner.cards[0];
    track.observe(&frame, size, Some(bounds), false, now);
    let reply = rail_replay_result(&frame, size, bounds, row, "手套");
    assert!(track.apply_scan(reply, &frame, size, now));
    scanner.next_locate = now + LOCATE_WHILE_TRACKING;
    assert!(!scanner.observe_frame(&frame, size, true, 1900, now, false));
    assert!(scanner.views()[0].is_some());
    frame.fill(32);
    assert!(scanner.observe_frame(&frame, size, true, 1900, now + Duration::from_millis(1), false));
    assert!(scanner.views()[0].is_none());
}

#[test]
fn only_a_fully_discarded_equipment_candidate_can_restore_the_hover_wait() {
    let mut scanner = AffixScanner::new(Path::new("."), false);
    let size = (2560, 1440);
    let frame = vec![32; size.0 * size.1 * 4];
    let bounds = RectI { x: 1278, y: 0, w: 540, h: 1000 };
    let start = Instant::now();
    for side in [0, 1] {
        scanner.cards[side].observe(&frame, size, Some(bounds), false, start);
        assert!(!scanner.equipment_hover_empty());
        scanner.cards[side].observe(&frame, size, None, false, start + Duration::from_millis(32));
        assert!(!scanner.equipment_hover_empty());
        scanner.cards[side].observe(&frame, size, None, false, start + Duration::from_millis(64));
        assert!(scanner.equipment_hover_empty());
    }
    scanner.in_flight = Some((0, 1));
    assert!(!scanner.equipment_hover_empty());
    scanner.in_flight = None;
    scanner.focus = rune_item::Focus::Empty;
    assert!(!scanner.equipment_hover_empty());
}

#[test]
fn single_rail_recovery_needs_both_bodies_and_a_live_focus_job() {
    let size = (2560, 1440);
    let mut frame = vec![32; size.0 * size.1 * 4];
    let mut scanner = AffixScanner::new(Path::new("."), false);
    let focus = RectI { x: 1353, y: 131, w: 544, h: 1249 };
    let worn = RectI { x: 806, y: 22, w: 562, h: 799 };
    let now = Instant::now();
    for (track, bounds) in scanner.cards.iter_mut().zip([focus, worn]) {
        paint_rail_replay_text(&mut frame, size.0, (bounds.x + 70) as usize);
        track.observe(&frame, size, Some(bounds), false, now);
        track.observe(&frame, size, Some(bounds), false, now + Duration::from_millis(32));
    }
    let opening = scanner.cards[0].opening.as_mut().unwrap();
    opening.attempts = 1;
    opening.submitted = Some(opening.sample.clone());
    assert!(!scanner.pending_comparison(&frame, size, worn));
    scanner.in_flight = Some((0, scanner.cards[0].generation));
    for bounds in [worn, focus] {
        let mut changed = frame.clone();
        for y in 290..620 {
            let i = (y * size.0 + bounds.x as usize) * 4;
            changed[i..i + bounds.w as usize * 4].fill(32);
        }
        assert!(!scanner.pending_comparison(&changed, size, worn));
    }
    assert!(scanner.pending_comparison(&frame, size, worn));
    let track = &mut scanner.cards[0];
    track.observe(&frame, size, None, false, now + Duration::from_millis(100));
    let title = RectI { x: 1420, y: 296, w: 140, h: 24 };
    // A title alone (or a failed read) cannot restore the missing focus.
    let partial = rail_replay_result(&frame, size, focus, title, "胸甲");
    assert!(!track.apply_scan(partial, &frame, size, now + Duration::from_millis(110)));
    assert!(!track.apply_scan(Err(AffixIssue::ReadFailed), &frame, size, now + Duration::from_millis(111)));
    track.observe(&frame, size, None, false, now + Duration::from_millis(170));
    assert!(track.opening.is_none() && track.active().is_none());
}

#[test]
fn glove_rail_replay_keeps_the_scan_in_flight() {
    // Bounds and times from the first hover of the 02-gloves capture.
    // Only the rail detector's bounds change; the pixels stand in for
    // the text that was still visible at the same position.
    let short = RectI { x: 1402, y: 146, w: 533, h: 881 };
    let long = RectI { x: 1402, y: 78, w: 533, h: 1065 };
    let first = RectI { x: 1395, y: 180, w: 540, h: 952 };
    let size = (2560, 1440);
    let mut frame = vec![32; size.0 * size.1 * 4];
    paint_rail_replay_text(&mut frame, size.0, 1450);
    let mut track = CardTrack::default();
    let start = Instant::now();
    for (ms, bounds) in [(218, first), (249, long), (281, long)] {
        track.observe(&frame, size, Some(bounds), false, start + Duration::from_millis(ms));
    }
    let generation = track.generation;
    let opening = track.opening.as_mut().unwrap();
    assert!(opening.can_scan(start + Duration::from_millis(281)));
    opening.attempts = 1;
    opening.submitted = Some(opening.sample.clone());
    let row = RectI { x: 1444, y: 296, w: 140, h: 24 };
    let first_reply = rail_replay_result(&frame, size, long, row, "测试手套");

    for (ms, bounds) in [(313, long), (349, short), (376, short), (410, long), (443, long), (478, long)] {
        track.observe(&frame, size, Some(bounds), false, start + Duration::from_millis(ms));
        assert_eq!(track.generation, generation, "frame at {ms} ms");
    }
    let opening = track.opening.as_ref().unwrap();
    assert_eq!(opening.first_seen, start + Duration::from_millis(218));
    assert_eq!(opening.attempts, 1);
    assert_eq!(opening.bounds, long);
    assert!(track.apply_scan(first_reply, &frame, size, start + Duration::from_millis(496)));
    assert_eq!(track.active().unwrap().rows, [row]);
    assert!(track.opening.is_none());
}

#[test]
fn a_replaced_tooltip_drops_its_reply_and_keeps_the_other_cards_identity() {
    let size = (2560, 1440);
    let mut frame = vec![32; size.0 * size.1 * 4];
    let mut scanner = AffixScanner::new(Path::new("."), false);
    let first = RectI { x: 1395, y: 180, w: 540, h: 952 };
    let short = RectI { x: 1402, y: 146, w: 533, h: 881 };
    let long = RectI { x: 1402, y: 78, w: 533, h: 1065 };
    let offsets = [(0, 0), (-600, 0)];
    let start = Instant::now();
    for (card, offset) in scanner.cards.iter_mut().zip(offsets) {
        paint_rail_replay_text(&mut frame, size.0, (1450 + offset.0) as usize);
        card.observe(&frame, size, Some(translated(first, offset)), false, start);
        card.observe(
            &frame, size, Some(translated(short, offset)), false, start + Duration::from_millis(32),
        );
    }
    let generations = scanner.cards.each_ref().map(|card| card.generation);
    // Replace the text under the same hovered rail, while the comparison
    // card still contains the item that its earlier OCR job read.
    for y in 301..610 {
        let row = y * size.0 * 4;
        frame[row + 1450 * 4..row + 1672 * 4].fill(32);
    }
    paint_rail_replay_text(&mut frame, size.0, 1454);
    for (card, offset) in scanner.cards.iter_mut().zip(offsets) {
        card.observe(
            &frame, size, Some(translated(long, offset)), false, start + Duration::from_millis(64),
        );
    }
    assert_ne!(scanner.cards[0].generation, generations[0]);
    assert_eq!(scanner.cards[1].generation, generations[1]);

    let targets = [target("手套", "测试手套", &["力量"])];
    let (reply, response) = mpsc::channel();
    scanner.response = response;
    for (index, offset) in offsets.into_iter().enumerate() {
        let bounds = translated(long, offset);
        let row = translated(RectI { x: 1444, y: 296, w: 140, h: 24 }, offset);
        reply.send(ScanReply {
            fresh: None,
            card: index, generation: generations[index], pixels: Vec::new(), timing: None,
            outcome: rail_replay_result(&frame, size, bounds, row, &format!("卡片 {index}")),
        }).unwrap();
        scanner.in_flight = Some((index, generations[index]));
        assert_eq!(scanner.update(&frame, size, &targets, true, 1990, false, None), index == 1);
    }
    assert!(scanner.views()[0].is_none());
    let comparison = scanner.views()[1].unwrap();
    assert_eq!(comparison.title, "卡片 1");
    assert_eq!(comparison.rows, [RectI { x: 844, y: 296, w: 140, h: 24 }]);
}

#[test]
fn identical_rect_new_text_rejects_success_and_failure_on_either_side() {
    let size = (840, 720);
    let bounds = RectI { x: 75, y: 175, w: 500, h: 535 };
    let row = RectI { x: 125, y: 296, w: 220, h: 24 };
    let mut old = vec![32; size.0 * size.1 * 4];
    let mut new = old.clone();
    paint_rail_replay_text(&mut old, size.0, 130);
    paint_rail_replay_text(&mut new, size.0, 134);
    let mut scanner = AffixScanner::new(Path::new("."), false);
    let (tx, rx) = mpsc::channel();
    scanner.response = rx;
    let targets = [target("手套", "测试手套", &["力量"])];
    let now = Instant::now();
    for side in 0..2 {
        let track = &mut scanner.cards[side];
        track.observe(&old, size, Some(bounds), false, now);
        let opening = track.opening.as_mut().unwrap();
        opening.submitted = Some(opening.sample.clone());
        opening.attempts = 2;
        track.issue = Some(AffixIssue::Incomplete);
        let generation = track.generation;
        let t = now + Duration::from_millis(32);
        let revoked = track.observe(&new, size, Some(bounds), false, t)
            | track.observe(&new, size, Some(bounds), false, t + Duration::from_millis(32));
        assert!(revoked);
        assert_ne!(track.generation, generation);
        assert_eq!(track.opening.as_ref().unwrap().attempts, 0);
        for outcome in [Err(AffixIssue::ReadFailed), rail_replay_result(&old, size, bounds, row, "旧物品")] {
            tx.send(ScanReply { fresh: None, card: side, generation, outcome, pixels: vec![], timing: None }).unwrap();
            scanner.in_flight = Some((side, generation));
            assert!(!scanner.update(&new, size, &targets, true, 500, false, None));
            assert!(scanner.cards[side].issue.is_none());
            assert!(scanner.views()[side].is_none());
        }
    }
}

#[test]
fn first_unverified_frame_hides_the_old_mark_but_a_rail_miss_alone_does_not() {
    let size = (840, 720);
    let bounds = RectI { x: 75, y: 175, w: 500, h: 535 };
    let row = RectI { x: 125, y: 296, w: 220, h: 24 };
    let mut frame = vec![32; size.0 * size.1 * 4];
    paint_rail_replay_text(&mut frame, size.0, 130);
    let mut track = CardTrack::default();
    let now = Instant::now();
    track.observe(&frame, size, Some(bounds), false, now);
    let result = rail_replay_result(&frame, size, bounds, row, "旧物品");
    assert!(track.apply_scan(result, &frame, size, now));
    assert!(!track.observe(&frame, size, None, true, now));
    assert!(track.active().is_some());
    frame.fill(32);
    assert!(track.observe(&frame, size, Some(bounds), false, now));
    assert!(track.active().is_none());
}

#[test]
fn card_text_tracks_translation_and_ignores_changes_outside_the_rows() {
    let size = (280, 140);
    let region = RectI { x: 28, y: 30, w: 76, h: 34 };
    let bounds = RectI { x: 16, y: 16, w: 130, h: 82 };
    let paint = |frame: &mut [u8], (dx, dy): (i32, i32)| {
        for y in 40..58 {
            for x in [36, 37, 40, 41, 44, 45, 72, 73] {
                frame[((y + dy) as usize * size.0 + (x + dx) as usize) * 4..][..3].fill(255);
            }
        }
    };
    let mut original = vec![40; size.0 * size.1 * 4];
    paint(&mut original, (0, 0));
    let stamp = TextStamp {
        source: bounds,
        regions: vec![(region, content_stamp(&original, size.0, size.1, region, size.1))],
    };
    original[(85 * size.0 + 12) * 4..].fill(210);
    assert_eq!(stamp.align(&original, size, bounds, (0, 0)), Some((0, 0)));

    let mut moved = vec![40; size.0 * size.1 * 4];
    paint(&mut moved, (96, 18));
    let approximate = translated(bounds, (97, 20));
    assert_eq!(stamp.align(&moved, size, approximate, (0, 0)), Some((96, 18)));
    for y in 58..76 {
        moved[(y * size.0 + 132) * 4..][..8].fill(40);
    }
    assert_eq!(stamp.align(&moved, size, approximate, (0, 0)), None);
}

#[test]
fn content_stamp_keeps_stable_tooltips_and_invalidates_a_changed_number() {
    let rect = RectI {
        x: 4,
        y: 4,
        w: 60,
        h: 36,
    };
    let original = vec![60; 70 * 44 * 4];
    let mut lit = vec![75; original.len()];
    let stamp = content_stamp(&original, 70, 44, rect, 1152);
    assert!(stamp.matches(text_blocks(&lit, 70, 44, rect, 1152)));
    for y in 16..24 {
        for x in [16, 17, 20, 21] {
            let i = (y * 70 + x) * 4;
            lit[i..i + 3].fill(255);
        }
    }
    assert!(!stamp.matches(text_blocks(&lit, 70, 44, rect, 1152)));
}

#[test]
fn horadric_glove_keeps_its_rows_through_a_glow_change_but_revokes_on_replacement() {
    // Native 1440p WGC pixels (1420,264)..(1680,420). Two phases of
    // one equipped glove, using the OCR boxes and rail changes from
    // the stationary hover. The frame at 1473 ms used to force scan 5.
    let size = (2560, 1440);
    let crop = RectI { x: 1402, y: 146, w: 533, h: 870 };
    let mut frame = vec![0; size.0 * size.1 * 4];
    let paint = |frame: &mut [u8], phase| {
        let name = format!("../../test/fixtures/equipment/horadric-{phase}.png");
        let mut img = image::open(name).unwrap().into_rgba8();
        assert_eq!(img.dimensions(), (260, 156));
        for px in img.pixels_mut() { px.0.swap(0, 2); }
        for (y, row) in img.as_raw().chunks_exact(4 * 260).enumerate() {
            let i = ((y + 264) * size.0 + 1420) * 4;
            frame[i..i + row.len()].copy_from_slice(row);
        }
    };
    paint(&mut frame, 'a');
    let mut job = empty_job(size.1);
    job.crop = crop;
    for y in crop.y..crop.y + crop.h {
        let i = (y as usize * size.0 + crop.x as usize) * 4;
        job.pixels.extend_from_slice(&frame[i..i + 4 * crop.w as usize]);
    }
    let lines = [
        ("重击优异手套", 1443, 277, 216, 38),
        ("赫拉迪姆传奇手套", 1444, 327, 211, 29),
        ("836物品强度", 1444, 359, 154, 31),
    ].map(|(text, x, y, w, h)| Line {
        text: text.into(), rect: RectI { x, y, w, h }, number_x: (y == 359).then_some(x),
    });
    let header = RectI { x: 1444, y: 327, w: 163, h: 63 };
    let stamp = TextStamp::new(&job, header, &lines, 0);
    let now = Instant::now();
    let mut track = CardTrack::default();
    track.observe(&frame, size, Some(crop), false, now);
    let mut result = rail_replay_result(&frame, size, crop, header, "重击优异手套").unwrap().unwrap();
    result.stamp = stamp;
    assert!(track.apply_scan(Ok(Some(result)), &frame, size, now));
    let generation = track.generation;
    let long = RectI { x: 1383, y: 131, w: 552, h: 1016 };
    let shifted = RectI { x: 1402, y: 112, w: 540, h: 889 };
    for (ms, bounds) in [(1112, long), (1266, shifted), (1403, crop), (1473, crop), (1545, long)] {
        if ms == 1473 {
            paint(&mut frame, 'b');
            // Prove that these captures actually disagree on the old edge check.
            let stamp = &track.cached.as_ref().unwrap().stamp;
            let (r, title) = stamp.regions.iter().find(|(r, _)| r.y == 273).unwrap();
            assert!(!title.matches(text_blocks(&frame, size.0, size.1, *r, size.1)));
        }
        let same = track.cached.as_ref().unwrap().stamp.matches(&frame, size, (0, 0));
        assert!(same);
        assert!(!track.observe(&frame, size, Some(bounds), same, now + Duration::from_millis(ms)));
        assert_eq!(track.generation, generation);
        assert_eq!(track.active().unwrap().title, "重击优异手套");
    }
    // Reject a partially covered glyph, one power digit, or an entire character.
    for (x, y, w, h) in [(1483, 287, 9, 18), (1447, 364, 12, 21), (1445, 281, 31, 31)] {
        paint(&mut frame, 'b');
        for yy in y..y + h {
            let i = (yy * size.0 + x) * 4;
            frame[i..i + 4 * w].fill(0);
        }
        let stamp = &track.cached.as_ref().unwrap().stamp;
        assert!(!stamp.matches(&frame, size, (0, 0)));
        assert_eq!(stamp.align(&frame, size, crop, (0, 0)), None);
    }
    assert!(track.observe(&frame, size, Some(crop), false, now + Duration::from_millis(1610)));
    assert!(track.active().is_none());
}

#[test]
fn mythic_heading_particles_do_not_clear_verified_affixes() {
    let size = (230, 1152);
    let crop = RectI { x: 0, y: 0, w: 230, h: 130 };
    let header = RectI { x: 22, y: 30, w: 130, h: 42 };
    let lines = [
        Line {
            text: "泰瑞尔之力".into(),
            rect: RectI { x: 22, y: 6, w: 140, h: 20 },
            number_x: None,
        },
        Line {
            text: "先祖神话暗金胸甲".into(),
            rect: RectI { x: 22, y: 30, w: 177, h: 20 },
            number_x: None,
        },
        Line {
            text: "900物品强度".into(),
            rect: RectI { x: 22, y: 54, w: 130, h: 18 },
            number_x: Some(22),
        },
        Line {
            text: "+300生命上限".into(),
            rect: RectI { x: 42, y: 86, w: 128, h: 20 },
            number_x: Some(42),
        },
    ];
    let job = ScanJob {
        card: 0,
        generation: 0,
        crop,
        height: 1152,
        pixels: vec![60; crop.w as usize * crop.h as usize * 4],
        core: Vec::new(),
        targets: vec![],
        vocabulary: Arc::default(),
        timing: None,
    };
    let stamp = TextStamp::new(&job, header, &lines, 0);
    let mut frame = job.pixels;
    frame.resize(size.0 * size.1 * 4, 60);
    let paint = |frame: &mut [u8], x, y| {
        for row in y..y + 8 {
            let i = (row * size.0 + x) * 4;
            frame[i..i + 8].fill(255);
        }
    };
    for phase in 0..8 {
        let x = 36 + phase * 16;
        paint(&mut frame, x, 14);
        paint(&mut frame, x, 36);
        assert!(stamp.matches(&frame, size, (0, 0)));
    }
    let mut new_power = frame.clone();
    paint(&mut new_power, 48, 60);
    assert!(!stamp.matches(&new_power, size, (0, 0)));
    paint(&mut frame, 48, 92);
    assert!(!stamp.matches(&frame, size, (0, 0)));
}

#[test]
fn highlights_five_25bm_helm_rows_with_separate_armor_marks() {
    let targets = [target("头盔", "主宰的威能",
        &["点力量", "护甲值", "生命上限", "点全元素抗性", "护甲值（回火）"])];
    let texts = ["主宰重盔", "先祖传奇头盔", "900 物品强度", "25 品质",
        "+151 点力量 +[125 - 151]", "+1531 护甲值 [1226 - 1531]",
        "+1813 生命上限 [1533 - 1813]", "+700 点全元素抗性 [568 - 700]",
        "+2500 护甲值 [1562 - 2500]", "需要等级 60"];
    let mut lines: Vec<_> = texts.iter().enumerate().map(|(i, text)| Line {
        text: text.to_string(),
        rect: RectI { x: 100, y: i as i32 * 25, w: 220, h: 20 },
        number_x: (i >= 2).then_some(100),
    }).collect();
    let scan = |lines: &[Line]| {
        let view = match_tooltip(lines, &targets, 1152).unwrap().unwrap();
        match_rows(view, &targets[0], lines, 1152)
    };
    let view = scan(&lines);
    assert_eq!(view.total, 5);
    assert_eq!(view.status(), CardStatus::Matched { hits: 5, total: 5, uncertain: false });
    assert!(view.missing.is_empty());
    assert_eq!(view.rows.iter().map(|r| r.y).collect::<Vec<_>>(), [0, 98, 123, 148, 173, 198]);
    lines.remove(8);
    let partial = scan(&lines);
    assert_eq!(partial.rows.len(), 5);
    assert_eq!(partial.status(), CardStatus::Matched { hits: 4, total: 5, uncertain: false });
    assert_eq!(partial.missing, ["护甲值（回火）"]);
}

#[test]
fn highlights_imprinted_helm_details_only_on_the_matching_comparison_card() {
    // OCR layout of the 25BM helm screenshot, including its split percentage
    // and right-aligned footer. The two comparison cards have separate crops.
    let scan = |title, card, x| {
        let job = ScanJob {
            card,
            crop: RectI { x, y: 14, w: 436, h: 630 },
            pixels: vec![32; 436 * 630 * 4],
            targets: vec![target("头盔", "主宰的威能", &["点力量"])],
            ..empty_job(1125)
        };
        let lines = [
            (title, 47, 128, 197, 32),
            ("传奇头盔", 47, 167, 85, 24),
            ("789物品强度", 47, 194, 120, 23),
            ("1,184护甲值", 46, 243, 133, 28),
            ("。+62点力量+[57-68]", 46, 272, 215, 23),
            ("+2至蛮力投掷[2-3]", 73, 354, 190, 25),
            ("已刻印:你获得100%[+][100-", 73, 383, 265, 24),
            ("150]%总护甲值,但闪避的冷却时", 73, 406, 304, 24),
            ("间增加100%。", 72, 430, 126, 25),
            ("需要等级:65", 298, 468, 105, 23),
            ("账号绑定", 324, 490, 78, 24),
            ("出售价格:30,539", 231, 530, 171, 25),
            ("耐久度:90/100", 268, 557, 135, 25),
            ("回火:3/3", 303, 582, 100, 24),
        ].map(|(text, x, y, w, h)| OcrLine { text: String::from(text), x, y, w, h }).into();
        finish_scan(&job, Some(OcrResponse { lines, timing: None })).unwrap().unwrap().views
    };
    let mut scanner = AffixScanner::new(Path::new("."), false);
    scanner.cards[0].views = scan("其他奇观兜帽", 0, 1081);
    scanner.cards[1].views = scan("主宰的奇观兜帽", 1, 641);
    let [Some(hovered), Some(equipped)] = scanner.views() else { panic!("expected both cards") };
    assert_eq!(hovered.rows.len(), 1);
    assert_eq!(equipped.rows.len(), 5);
    for y in [158, 298, 409, 432, 456] {
        assert!(equipped.rows.iter().any(|row| row.y <= y && y < row.y + row.h), "y={y}");
    }
    assert!(equipped.rows.iter().all(|row| row.x >= 641 && row.x + row.w <= 1077
        && row.y + row.h <= 482));
    assert_eq!(equipped.stats.len(), 1);
    assert_eq!(equipped.rows[equipped.stats[0].0].y, 284);
}

#[test]
fn offering_counts_are_not_percentages_or_equipment_durability() {
    for line in [
        "策尔加尔(300/25)-倦怠 精准", "策尔 加尔 （300 ／ 25）",
        "珀夸(5/50)-贪食 疾行如风", "跋 奎（50／500） — 柔若无骨 壁垒", "珀扎(5/350)-贪食 神秘",
    ] {
        assert!(rune_heading(line));
    }
    for text in [
        "耐久度:70/100", "3/3", "护甲值(100%)", "稀有胸甲（0/2）", "连击伤害(2/3秒)",
        "插槽(1/2)", "护甲(2/3)-100", "珀(5/50)-贪食 疾行如风",
    ] {
        assert!(!rune_heading(text));
    }
}

#[test]
fn clips_a_native_single_line_aspect_to_the_first_footer() {
    let mut job = ScanJob {
        crop: RectI { x: 0, y: 0, w: 430, h: 250 },
        pixels: vec![32; 430 * 250 * 4],
        targets: vec![target("头盔", "主宰的威能", &[])],
        ..empty_job(1152)
    };
    for y in 156..160 {
        for x in 27..31 {
            let index = (y * 430 + x) * 4;
            job.pixels[index..index + 4].copy_from_slice(&[12, 102, 205, 255]);
        }
    }
    for footer in ["需要等级:65", "账号绑定", "出售价格:30,539", "耐久度:90/100",
        "回火:3/3", "镶孔", "空插槽", "已镶嵌"] {
        let lines = [
            ("主宰的奇观兜帽", 20, 10),
            ("传奇头盔", 20, 42),
            ("789物品强度", 20, 70),
            ("你获得100%总护甲值。", 47, 148),
            (footer, 47, 169),
            ("下方的其他文字", 47, 197),
        ].map(|(text, x, y)| OcrLine { text: text.into(), x, y, w: 160, h: 21 }).into();
        let result = finish_scan(&job, Some(OcrResponse { lines, timing: None })).unwrap().unwrap();
        assert_eq!(result.views[0].status(), CardStatus::MarkedOnly);
        let rows = &result.views[0].rows;
        assert_eq!(rows.len(), 2, "{footer}");
        assert_eq!(rows[1].y + rows[1].h, 169, "{footer}");
    }
}

#[test]
fn ignores_base_stats_and_comparison_losses() {
    let rows = [
        ("护甲", 0, None),
        ("先祖传奇胸甲", 25, None),
        ("900 物品强度", 53, Some(100)),
        ("2,805 护甲值 (+10.4% 坚韧)", 100, Some(100)),
        ("I。+101 点意カ [100-121]", 130, Some(126)),
        ("小+4 愤怒回夏 [3-4]", 155, Some(126)),
        ("装备时损失属性:", 180, None),
        ("+1,500 生命上限", 205, Some(126)),
    ];
    let lines = rows.map(|(text, y, number_x)| Line {
        text: text.into(),
        rect: RectI {
            x: number_x.unwrap_or(100),
            y,
            w: 150,
            h: 20,
        },
        number_x,
    });
    let target = GearAffixes {
        slot: "胸甲".into(),
        name: "任意".into(),
        item_power: None, effects: None,
        labels: ["点意力", "愤怒回复", "生命上限", "护甲值"]
            .map(String::from)
            .into(),
        unresolved: 0,
    };
    let targets = [target];
    let view = match_tooltip(&lines, &targets, 1152).unwrap().unwrap();
    let mut other_slot = targets[0].clone();
    other_slot.labels.retain(|key| key != "愤怒回复");
    let core_names = ["愤怒回复".into(), "生命上限".into()];
    let vocabulary = AffixVocabulary::new(other_slot.labels.iter().chain(&core_names).map(String::as_str));
    let job = ScanJob { core: core_names.into(), ..empty_job(1152) };
    let core = match_core_rows(view.clone(), &other_slot, &vocabulary, &lines, &job);
    assert_eq!(core.stats, [(0, "点意力".into(), false)]);
    assert_eq!(core.rows.len(), 1);
    let same_slot = match_core_rows(view.clone(), &targets[0], &vocabulary, &lines, &job);
    assert_eq!(same_slot.stats, [(0, "点意力".into(), false), (1, "愤怒回复".into(), true)]);
    assert_eq!(core.missing, ["生命上限", "护甲值"]);
    let result = match_rows(view, &targets[0], &lines, 1152);
    assert_eq!(result.rows.len(), 2);
    assert_eq!(result.missing, ["生命上限", "护甲值"]);
    assert!(result.missing_is_known());
}
