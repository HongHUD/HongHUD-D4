//! Offline measurements for the identity tracker. No game, guide or desktop session required.
use super::*;
use crate::scene::Scene;
use std::hint::black_box;

fn load(name: &str) -> image::RgbaImage {
    let mut image = image::open(format!("../../test/fixtures/{name}.png"))
        .unwrap()
        .into_rgba8();
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    image
}

fn frame(img: &image::RgbaImage) -> ClassFrame<'_> {
    ClassFrame::new(img.as_raw(), img.width() as _, img.height() as _).unwrap()
}

fn dim_bar(hud: &image::RgbaImage) -> image::RgbaImage {
    let mut dim = hud.clone();
    for i in 0..6 {
        for y in 1306..1376 {
            for x in 1037..1106 {
                let pixel = dim.get_pixel_mut(x + i * 84, y);
                for c in &mut pixel.0[..3] {
                    *c /= 2;
                }
            }
        }
    }
    dim
}

#[test]
fn uniform_dimming_is_rechecked_once_if_it_persists() {
    let hud = load("class/eternal-warlock-hud");
    let dim = dim_bar(&hud);
    let mut tracker = ClassTracker::default();
    let start = Instant::now();
    for (ms, img, full) in [
        (0, &hud, true),
        (100, &hud, true),
        (200, &dim, false),
        (500, &dim, false),
        (1099, &dim, false),
        (1199, &dim, true),
        (1600, &dim, false),
        (61_199, &dim, false),
    ] {
        assert_eq!(
            tracker.observe_scene(frame(img), start + Duration::from_millis(ms), Scene::Idle),
            full,
            "at {ms}"
        );
        if ms >= 100 {
            assert_eq!(tracker.state, State::Locked(CharacterClass::Warlock));
        }
    }
}

#[test]
#[ignore = "release measurement of repeated fresh frames, excluding capture and page classification"]
fn stable_class_cost() {
    use CharacterClass::*;
    let hud = load("class/eternal-warlock-hud");
    let dim = dim_bar(&hud);
    let mut effect = hud.clone();
    // Simulate small changes inside each slot. Keep the actual icon and rails.
    for i in 0..6 {
        for y in 1322..1326 {
            for x in 1061..1065 {
                effect.get_pixel_mut(x + i * 84, y).0[1] ^= 32;
            }
        }
    }
    let gear = load("realms/realm-eternal-weapons");
    let panel = load("class/tab-paladin-tree");
    let covered = load("realms/realm-season-map");
    for (name, first, a, b, scene, interval, hero) in [
        ("hud", &hud, &hud, &hud, Scene::Idle, 96, Warlock),
        ("effects", &hud, &hud, &effect, Scene::Idle, 96, Warlock),
        ("dimming", &hud, &hud, &dim, Scene::Idle, 96, Warlock),
        (
            "equipment",
            &gear,
            &gear,
            &gear,
            Scene::Equipment,
            70,
            Barbarian,
        ),
        (
            "emblem",
            &panel,
            &panel,
            &panel,
            Scene::SkillTree(crate::matcher::ViewKind::Panel),
            64,
            Paladin,
        ),
        (
            "covered",
            &gear,
            &covered,
            &covered,
            Scene::Unknown,
            96,
            Barbarian,
        ),
    ] {
        let mut tracker = ClassTracker::default();
        let zero = Instant::now();
        for ms in [0, 110] {
            tracker.observe_scene(frame(first), zero + Duration::from_millis(ms), scene);
        }
        assert_eq!(tracker.trusted(), Some(hero), "{name}");
        let mut samples = Vec::new();
        let mut checks = 0;
        for i in 0..600 {
            let time = zero + Duration::from_millis(220 + interval * i);
            let current = frame(if i % 4 < 2 { a } else { b });
            let start = Instant::now();
            checks += usize::from(tracker.observe_scene(black_box(current), time, scene));
            samples.push(start.elapsed().as_nanos());
            assert_eq!(tracker.trusted(), Some(hero), "{name} at {i}");
        }
        samples.sort_unstable();
        println!(
            "{name} n={} checks={checks} ns mean={} p50={} p95={} max={}",
            samples.len(),
            samples.iter().sum::<u128>() / samples.len() as u128,
            samples[299],
            samples[569],
            samples[599]
        );
    }
}

fn canvas(img: &image::RgbaImage) -> crate::paragon::Frame<'_> {
    crate::paragon::Frame {
        pixels: img.as_raw(),
        width: img.width() as _,
        height: img.height() as _,
    }
}

#[test]
fn static_locks_stop_matching_but_new_icons_still_suspend_without_a_lobby() {
    use CharacterClass::*;
    let a = load("class/tab-paladin-tree");
    let b = load("class/tab-eternal-warlock-tree");
    let mut t = ClassTracker::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    for ms in [0, 100] {
        assert!(t.observe_scene(frame(&a), at(ms), Scene::Idle));
    }
    assert_eq!(t.state, State::Locked(Paladin));
    for ms in [220, 320, 610, 5900, 60_000] {
        assert!(!t.observe_scene(frame(&a), at(ms), Scene::Idle));
    }
    assert!(t.observe_scene(frame(&b), at(60_100), Scene::Idle));
    assert!(t.suspended());
    assert_eq!(t.trusted(), None);
    assert_eq!(
        t.confirmation_delay(at(60_196)),
        Some(Duration::from_millis(4))
    );
    assert!(t.observe_scene(frame(&b), at(60_200), Scene::Idle));
    assert_eq!(t.state, State::Locked(Warlock));
    assert_eq!(t.confirmation_delay(at(60_200)), None);
    for exit in [Scene::Disconnected, Scene::CharacterSelection] {
        t.observe_scene(frame(&a), at(60_201), exit);
        assert_eq!(t.state, State::Unknown);
        assert!(t.watch.is_none());
        assert!(t.confirmation_delay(at(60_201)).is_none());
        t.observe_scene(frame(&b), at(60_202), Scene::Idle);
        assert_eq!(t.trusted(), None);
    }
}

#[test]
fn empty_bar_color_can_recover_after_a_gap_but_not_overwrite_a_live_icon_lock() {
    use CharacterClass::*;
    let mut tracker = ClassTracker::default();
    let hud = load("class/eternal-warlock-hud");
    let orb = load("class/tab-paladin-orbs");
    let start = Instant::now();
    for i in 0..2 {
        tracker.update(frame(&hud), start + INTERVAL * i, false);
    }
    assert_eq!(tracker.state, State::Locked(Warlock));
    for i in 2..25 {
        tracker.update(frame(&orb), start + INTERVAL * i, false);
        assert_eq!(tracker.state, State::Locked(Warlock));
    }
    tracker.interrupt_sampling();
    assert!(tracker.suspended());
    assert_eq!(tracker.confirmed(), Some(Warlock));
    assert_eq!(tracker.trusted(), None);
    tracker.update(frame(&orb), start + INTERVAL * 25, false);
    assert_eq!(tracker.trusted(), None);
    tracker.update(frame(&orb), start + INTERVAL * 26, false);
    assert_eq!(tracker.state, State::Tentative(Paladin, None));
    assert!(!tracker.suspended());
}

#[test]
fn only_the_first_return_frame_can_restore_the_same_identified_board() {
    use CharacterClass::*;
    let board = load("paragon/eternal-zoom");
    let gear = load("realms/realm-eternal-weapons");
    let empty = image::RgbaImage::new(board.width(), board.height());
    let image = canvas(&board);
    let scene = crate::scene::classify(&image, frame(&board));
    assert!(matches!(scene, Scene::Paragon(_)));
    let mut tracker = ClassTracker::default();
    let start = Instant::now();
    tracker.observe_scene(frame(&gear), start, Scene::Equipment);
    tracker.observe_scene(frame(&board), start + INTERVAL, scene);
    assert_eq!(tracker.state, State::Locked(Barbarian));
    tracker.remember_canvas(&image, scene);
    tracker.interrupt_sampling();
    assert_eq!(tracker.trusted(), None);
    assert_eq!(tracker.resume_canvas(&image, scene), Some(Barbarian));
    assert_eq!(tracker.trusted(), Some(Barbarian));
    let different = load("paragon/eternal-paragon-center");
    let snapshot = panel::PausedCanvas::capture(&image, scene).unwrap();
    assert!(!snapshot.resumes(&canvas(&different), scene));
    // The whole class-specific crest lies between two motion-sampling rows.
    let mut changed_crest = board.clone();
    for y in 649..674 {
        for x in 2265..2290 {
            changed_crest.get_pixel_mut(x, y).0[1] ^= 127;
        }
    }
    let Scene::Paragon(field) = scene else {
        unreachable!()
    };
    assert_eq!(
        image.panel_stamp(field.clip),
        canvas(&changed_crest).panel_stamp(field.clip)
    );
    assert!(!snapshot.resumes(&canvas(&changed_crest), scene));
    tracker.remember_canvas(&image, scene);
    tracker.interrupt_sampling();
    assert_eq!(tracker.resume_canvas(&canvas(&empty), scene), None);
    assert_eq!(tracker.resume_canvas(&image, scene), None);
    assert_eq!(tracker.trusted(), None);
    assert!(tracker.suspended());
    assert!(panel::PausedCanvas::capture(&canvas(&empty), scene).is_none());
}

#[test]
#[ignore = "release differential replay using D4_SCENE_REPLAY, not a chronological play session"]
fn external_class_watch() {
    let cases: Vec<(usize, std::path::PathBuf)> = serde_json::from_slice(
        &std::fs::read(std::env::var_os("D4_SCENE_REPLAY").unwrap()).unwrap(),
    )
    .unwrap();
    assert!(!cases.is_empty());
    let mut fast = ClassTracker::default();
    let mut reference = ClassTracker::default();
    let mut scenes = crate::scene::SceneTracker::default();
    let mut now = Instant::now();
    let (mut reads, mut reference_reads, mut changes) = (0, 0, 0);
    for (id, path) in &cases {
        let mut img = image::load_from_memory(&std::fs::read(path).unwrap())
            .unwrap()
            .to_rgba8();
        for p in img.pixels_mut() {
            p.0.swap(0, 2);
        }
        let class = frame(&img);
        let observed = crate::scene::classify(&canvas(&img), class);
        // Two simulated new captures per input to exercise both votes. The
        // reference uses the same voting policy and slot cache but bypasses Watch.
        for _ in 0..2 {
            now += Duration::from_millis(110);
            scenes.observe_frame(observed, Some(class));
            let previous = fast.trusted();
            reads += usize::from(fast.observe_scene(class, now, scenes.actionable()));
            reference.watch = None;
            reference_reads +=
                usize::from(reference.observe_scene(class, now, scenes.actionable()));
            assert_eq!(fast.state, reference.state, "input {id}, {observed:?}");
            changes += usize::from(previous != fast.trusted());
        }
    }
    println!(
        "{} inputs, {changes} identity transitions, {reads}/{reference_reads} full probes",
        cases.len()
    );
}

#[test]
fn capture_and_focus_boundaries_cannot_join_votes_or_revive_a_failed_frame() {
    use crate::capture::CaptureStatus::*;
    use crate::runtime::schedule::Observations;
    use CharacterClass::*;
    let img = load("class/eternal-warlock-hud");
    let live = canvas(&img);
    let mut observed = Observations::default();
    let start = Instant::now();
    let tick = |o: &mut Observations, status, dimensions, ms| {
        let (fresh, usable) = o.capture(status, dimensions);
        if fresh {
            o.scenes.observe_frame(Scene::Idle, Some(frame(&img)));
        }
        if usable {
            o.classes.observe(
                &live,
                &o.scenes,
                fresh,
                true,
                start + Duration::from_millis(ms),
            );
        }
    };
    tick(&mut observed, NewFrame, true, 0);
    for ms in [20, 99, 100, 210] {
        tick(&mut observed, Unchanged, true, ms);
        assert_eq!(observed.classes.trusted(), None);
    }
    tick(&mut observed, Error, false, 220);
    assert_eq!(observed.classes.state, State::Unknown);
    tick(&mut observed, NewFrame, true, 240);
    assert_eq!(observed.classes.trusted(), None);
    tick(&mut observed, NewFrame, false, 350);
    assert_eq!(observed.classes.state, State::Unknown);
    tick(&mut observed, NewFrame, true, 460);
    assert_eq!(observed.classes.trusted(), None);
    tick(&mut observed, NewFrame, true, 560);
    assert_eq!(observed.classes.trusted(), Some(Warlock));
    observed.reset_context(false); // Switching guides doesn't change the player.
    assert_eq!(observed.classes.trusted(), Some(Warlock));
    observed.reset_context(true);
    assert_eq!(observed.classes.background_class(), Some(Warlock));
    assert!(observed.classes.suspended());
    tick(&mut observed, Unchanged, true, 580);
    assert_eq!(observed.classes.trusted(), None);
    tick(&mut observed, NewFrame, true, 590);
    assert_eq!(observed.classes.trusted(), None);
    tick(&mut observed, NewFrame, true, 690);
    assert_eq!(observed.classes.trusted(), Some(Warlock));
}

#[test]
fn a_pending_vote_only_pulls_forward_the_next_capture() {
    use crate::{
        capture::{CapturePace, CaptureStatus},
        runtime::{schedule::CaptureHints, WorkMode},
    };
    let mut pace = CapturePace::default();
    let mut tracker = ClassTracker::default();
    let start = Instant::now();
    let hud = load("class/eternal-warlock-hud");
    for (ms, deadline) in [(0, 96), (96, 100), (100, 196)] {
        let now = start + Duration::from_millis(ms);
        assert!(pace.ready(now));
        tracker.update(frame(&hud), now, false);
        CaptureHints {
            class_delay: tracker.confirmation_delay(now),
            ..Default::default()
        }
        .apply(&mut pace, now, CaptureStatus::NewFrame, WorkMode::Idle);
        assert!(!pace.ready(start + Duration::from_millis(deadline - 1)));
        assert!(pace.ready(start + Duration::from_millis(deadline)));
    }
    assert_eq!(tracker.trusted(), Some(CharacterClass::Warlock));
}

#[test]
fn late_panel_answer_cannot_override_an_icon_on_the_current_frame() {
    use CharacterClass::*;
    let current = load("class/eternal-warlock-hud");
    let mut tracker = ClassTracker::default();
    let now = Instant::now();
    tracker.accept_panel(frame(&current), Barbarian, now);
    assert!(tracker.disputed());
    assert_eq!(tracker.trusted(), None);
    assert_eq!(tracker.status().event, "conflict");
    tracker.update(frame(&current), now + INTERVAL, false);
    assert_eq!(tracker.trusted(), None);
    tracker.update(frame(&current), now + INTERVAL * 2, false);
    assert_eq!(tracker.trusted(), Some(Warlock));
}

#[test]
fn interrupting_a_covered_board_rechecks_the_first_fresh_frame_only() {
    use crate::capture::CaptureStatus::*;
    use crate::runtime::schedule::Observations;
    use CharacterClass::*;
    let mut img = load("paragon/eternal-zoom");
    // Remove all direct class cues while retaining the actual board.
    img.as_mut()[..2560 * 68 * 4].fill(0);
    img.as_mut()[2560 * 1200 * 4..].fill(0);
    let image = canvas(&img);
    let scene = crate::scene::classify(&image, frame(&img));
    assert!(matches!(scene, Scene::Paragon(_)));
    let mut seen = Observations::default();
    let now = Instant::now();
    seen.capture(NewFrame, true);
    seen.classes.state = State::Locked(Barbarian);
    seen.scenes.observe(scene);
    seen.scenes.observe(scene);
    seen.remember_canvas(&image);
    assert_eq!(seen.capture(Error, false), (false, false));
    assert!(seen.classes.suspended());
    for _ in 0..5 {
        assert_eq!(seen.capture(Unchanged, false), (false, false));
        assert_eq!(seen.classes.trusted(), None);
    }
    assert_eq!(seen.capture(NewFrame, true), (true, true));
    seen.scenes.observe(scene);
    seen.classes.observe(&image, &seen.scenes, true, true, now);
    assert_eq!(seen.classes.trusted(), Some(Barbarian));
    assert_eq!(seen.classes.status().event, "same_canvas");
    assert_eq!(seen.scenes.actionable(), Scene::Idle); // Still waiting for the second page frame.
}
