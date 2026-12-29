#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod native_ocr;
mod hero_select;
mod panel_text;
mod affix;
mod affix_card;
mod arsenal;
mod artisan;
mod affix_trace;
mod card_bench;

#[path = "../../shared/card_event.rs"]
mod card_event;
mod card_mode;
#[path = "../../shared/panel_assets.rs"]
mod panel_assets;
use card_mode::{current as card_mode, CardMode};
mod background;
#[path = "../../shared/build_data/mod.rs"]
mod build_data;
mod capture;
mod character_class;
mod desktop_session;
#[path = "../../shared/session.rs"]
mod session;
mod feedback;
mod hellwyrm;
mod temper;
mod icon_rim;
mod matcher;
mod motion;
mod overlay;
mod paragon;
mod paragon_surface;
mod prism_icons;
mod rim_dump;
mod rank_digits;
mod rune_bag;
mod scene;
mod scene_report;
mod scene_symbols;
mod ui_layout;
mod runtime;
use runtime::run_overlay;
mod skill_search;
mod skill_progress;
#[path = "../../shared/diagnostics/log.rs"]
mod diagnostics_log;
#[path = "../../shared/diagnostics/settings.rs"]
mod diagnostics_settings;
#[path = "../../shared/hellwyrm_data.rs"]
mod hellwyrm_data;
mod telemetry;
mod expertise;
mod mercenary_panel;
mod talisman;
mod warplan;
mod warplan_display;
mod warplan_trace;

use build_data::BuildData;
use capture::WindowTarget;
#[cfg(test)]
use capture::{CapturePace, CaptureStatus};
#[cfg(test)]
use desktop_session::Selection;
#[cfg(test)]
use std::thread;
#[cfg(test)]
use character_class::ClassFrame;
use matcher::{MatchResult, SkillTreeMatcher};
use overlay::Direct2DOverlay;
use scene::Scene;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use telemetry::Level;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

// Retrying every event-loop tick on device loss can starve the game. Hide
// immediately and only clear the error after a successful presentation.
#[derive(Default)]
struct Presentation {
    retry_at: Option<Instant>,
    failures: u8,
    cancelled: bool,
    reattach: bool,
}

impl Presentation {
    fn ready(&self, now: Instant) -> bool {
        self.retry_at.is_none_or(|at| now >= at)
    }

    // Run after EndDraw, before either presentation backend. A move only
    // invalidates screen coordinates. Even a short observed focus loss
    // invalidates the session, including a return to the same HWND.
    fn authorize(&mut self, expected: WindowTarget, latest: Option<WindowTarget>) -> bool {
        self.cancelled = latest != Some(expected);
        self.reattach = latest.is_none_or(|w| !w.same_surface(expected));
        !self.cancelled
    }

    fn record(&mut self, submitted: bool, now: Instant) {
        if submitted {
            self.retry_at = None;
            self.failures = 0;
        } else {
            // Both backends failed. Keep the first retry quick, but avoid
            // re-painting a broken full-screen layer ten times per second.
            let delay = Duration::from_millis(100 << self.failures.min(3));
            self.retry_at = Some(now + delay);
            self.failures = self.failures.saturating_add(1);
        }
    }
}

// Focus changes invalidate captured pixels, not the confirmed character.
fn update_foreground(
    active: &mut Option<WindowTarget>,
    next: Option<WindowTarget>,
) -> bool {
    let previous = std::mem::replace(active, next);
    match (previous, next) {
        (Some(previous), Some(next)) => !previous.same_surface(next),
        (None, None) => false,
        _ => true,
    }
}

// A missing local template disables only skill recognition for this snapshot.
fn load_skill_matcher(assets: &Path, cache: &Path, build: &BuildData) -> Option<SkillTreeMatcher> {
    match SkillTreeMatcher::for_build(assets, cache, build) {
        Ok(matcher) => Some(matcher),
        Err(error) => {
            telemetry::event(Level::Warn, "skill_templates_unavailable", error);
            None
        }
    }
}

// Routing only authorizes a search. A locked pose is the evidence used by the renderer.
fn update_skill_candidate(
    matcher: &mut SkillTreeMatcher,
    current: &mut MatchResult,
    scene: Scene,
    class_confirmed: bool,
) -> bool {
    let view = match scene {
        Scene::SkillTree(view) => Some(view),
        _ => None,
    };
    let changed = matcher.set_skill_view(view, class_confirmed && view.is_some());
    if changed {
        *current = MatchResult::idle(0.0);
    }
    changed
}

fn find_data_dir() -> PathBuf {
    let candidates = [PathBuf::from("data"), PathBuf::from("../data"), PathBuf::from("../../data")];
    for c in candidates {
        if c.join("assets/ocr").is_dir() {
            return c;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in ["data", "../data", "../../data", "../../../data", "../../../../data"] {
                let p = dir.join(rel);
                if p.join("assets/ocr").is_dir() {
                    return p;
                }
            }
        }
    }
    PathBuf::from("data")
}

fn working_set_mb() -> f64 {
    unsafe {
        let mut pmc = PROCESS_MEMORY_COUNTERS::default();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb).is_ok() {
            return pmc.WorkingSetSize as f64 / (1024.0 * 1024.0);
        }
        0.0
    }
}

#[cfg(test)]
mod equipment_replay;

#[cfg(test)]
mod tests {
    use super::*;
    use capture::GameWindows;

    #[test]
    #[ignore = "release timing while Diablo IV remains in foreground"]
    fn foreground_recheck_cost() {
        let mut windows = GameWindows::default();
        let target = windows.foreground().expect("focus Diablo IV before measuring");
        let mut layer = Presentation::default();
        for round in 1..=2 {
            let mut costs = Vec::with_capacity(200);
            for _ in 0..200 {
                thread::sleep(Duration::from_millis(10));
                let start = Instant::now();
                let accepted = layer.authorize(target, windows.foreground());
                costs.push(start.elapsed().as_nanos());
                assert!(accepted, "target changed, discard this run");
            }
            costs.sort_unstable();
            eprintln!("foreground {round} n=200 p50={} p95={} max={} ns", costs[99], costs[189], costs[199]);
        }
    }

    #[test]
    fn window_change_during_draw_cancels_the_submission() {
        use windows::Win32::Foundation::HWND;
        let a = WindowTarget { hwnd: HWND(std::ptr::dangling_mut()), left: 0, top: 0, width: 2560, height: 1440 };
        let moved = WindowTarget { left: -2560, ..a };
        let mut presentation = Presentation::default();
        for next in [None, Some(WindowTarget { hwnd: HWND::default(), ..a }),
                     Some(WindowTarget { width: 1920, ..a })] {
            assert!(!presentation.authorize(a, next));
            assert!(presentation.cancelled && presentation.reattach);
            // The normal foreground poll now sees the initial surface again.
            // Without remembering the interruption, the queued frame survives.
            let mut active = Some(a);
            assert!(!update_foreground(&mut active, Some(a)));
            assert!(std::mem::take(&mut presentation.reattach));
            assert!(presentation.retry_at.is_none());
        }
        assert!(!presentation.authorize(a, Some(moved)));
        assert!(presentation.cancelled && !presentation.reattach);
        assert!(presentation.authorize(moved, Some(moved)));
        assert!(!presentation.cancelled && !presentation.reattach);
    }

    #[test]
    fn failed_submission_stays_unpublished_until_retry_succeeds() {
        let mut layer = Presentation::default();
        let now = Instant::now();
        layer.record(false, now);
        assert!(!layer.ready(now + Duration::from_millis(99)));
        assert!(layer.ready(now + Duration::from_millis(100)));
        assert!(layer.retry_at.is_some());
        layer.record(true, now + Duration::from_millis(100));
        assert_eq!(layer.retry_at, None);
    }

    #[test]
    fn persistent_draw_failures_back_off_and_success_restores_fast_retry() {
        let mut layer = Presentation::default();
        let mut now = Instant::now();
        for ms in [100, 200, 400, 800, 800, 800] {
            layer.record(false, now);
            now += Duration::from_millis(ms);
            assert!(!layer.ready(now - Duration::from_millis(1)));
            assert!(layer.ready(now));
        }
        layer.record(true, now);
        assert!(layer.ready(now));
        layer.record(false, now);
        assert!(layer.ready(now + Duration::from_millis(100)));
    }

    #[test]
    fn war_plans_use_a_separate_guide() {
        assert_panel_scene("war-plans.png", Scene::Warplan);
    }

    #[test]
    fn spirit_brazier_stays_idle() {
        assert_panel_scene("spirit-brazier.png", Scene::Idle);
    }

    #[test]
    fn blacksmith_salvage_stays_idle() {
        assert_panel_scene("blacksmith-salvage.png", Scene::Idle);
    }

    #[test]
    fn blacksmith_with_visible_gear_column_enters_equipment_and_locates_cards() {
        let mut image = image::open(Path::new("../../test/fixtures/blacksmith-compare.jpg"))
            .unwrap()
            .into_rgba8();
        for pixel in image.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let (w, h) = (image.width() as usize, image.height() as usize);
        let frame = paragon::Frame { pixels: image.as_raw(), width: w, height: h };
        let class = ClassFrame::new(frame.pixels, w, h).unwrap();
        assert!(class.activity_panel_visible());
        assert!(class.gear_column_visible());
        assert_eq!(class.equipment_pointer((120, 300)), (120, 300));
        assert_eq!(scene::classify(&frame, class), Scene::Equipment);
        let mut locator = affix_card::CardLocator::default();
        let cards = locator
            .find::<false>(frame.pixels, (w, h), (w as i32) * 9 / 10)
            .expect("should locate tooltip cards next to blacksmith");
        assert!(cards.equipped.is_some(), "should locate both comparison cards");
    }

    fn assert_panel_scene(file: &str, expected: Scene) {
        let mut image = image::open(Path::new("../../test/fixtures").join(file)).unwrap().into_rgba8();
        for pixel in image.pixels_mut() { pixel.0.swap(0, 2); }
        let frame = paragon::Frame {
            pixels: image.as_raw(),
            width: image.width() as usize,
            height: image.height() as usize,
        };
        let class = ClassFrame::new(frame.pixels, frame.width, frame.height).unwrap();
        assert_eq!(scene::classify(&frame, class), expected, "{file}");
    }

    #[test]
    fn warehouse_controls_select_equipment_and_town_returns_to_idle() {
        // Only the stash and bag controls are retained from these two 1440p captures.
        for (png, warehouse) in [
            (include_bytes!("../../../test/fixtures/warehouse-stash.png").as_slice(), true),
            (include_bytes!("../../../test/fixtures/warehouse-town.png").as_slice(), false),
        ] {
            let mut image = image::load_from_memory(png).unwrap().into_rgba8();
            for pixel in image.pixels_mut() { pixel.0.swap(0, 2); }
            let (width, height) = (image.width() as usize, image.height() as usize);
            let frame = paragon::Frame { pixels: image.as_raw(), width, height };
            let class = ClassFrame::new(frame.pixels, width, height).unwrap();
            assert_eq!(class.stash_visible(), warehouse);
            let selected = scene::classify(&frame, class);
            if warehouse {
                assert_eq!(selected, Scene::Equipment);
            } else {
                assert_eq!(selected, Scene::Unknown);
            }
        }
    }

    #[test]
    fn ring_card_covering_the_sort_button_stays_on_equipment() {
        let bytes = include_bytes!("../../../test/fixtures/ring-compare-tabs.png");
        let mut image = image::load_from_memory(bytes).unwrap().into_rgba8();
        for pixel in image.pixels_mut() { pixel.0.swap(0, 2); }
        let (w, h) = (image.width() as usize, image.height() as usize);
        let frame = paragon::Frame { pixels: image.as_raw(), width: w, height: h };
        let class = ClassFrame::new(frame.pixels, w, h).unwrap();
        assert_eq!(class.equipment_pointer((120, 300)), (120, 300));
        assert_eq!(scene::classify(&frame, class), Scene::Equipment);
    }

    #[test]
    fn controller_inventory_and_stash_enter_equipment_and_locate_cards() {
        for (jpg, expect_equipment, expect_stash) in [
            (include_bytes!("../../../test/fixtures/controller-inventory.jpg").as_slice(), true, false),
            (include_bytes!("../../../test/fixtures/controller-stash.jpg").as_slice(), false, true),
        ] {
            let mut image = image::load_from_memory(jpg).unwrap().into_rgba8();
            for pixel in image.pixels_mut() { pixel.0.swap(0, 2); }
            let (w, h) = (image.width() as usize, image.height() as usize);
            let frame = paragon::Frame { pixels: image.as_raw(), width: w, height: h };
            let class = ClassFrame::new(frame.pixels, w, h).unwrap();
            assert_eq!(class.equipment_visible(), expect_equipment);
            let pointer = class.equipment_pointer((0, 0));
            if expect_equipment {
                assert_eq!(pointer, class.equipment_pointer((w as i32 - 1, h as i32 - 1)));
                assert_eq!(pointer.1, -1);
            } else {
                assert_eq!(pointer, (0, 0));
            }
            assert_eq!(class.stash_visible(), expect_stash);
            assert_eq!(scene::classify(&frame, class), Scene::Equipment);
            let mut locator = affix_card::CardLocator::default();
            let cards = locator.find::<true>(frame.pixels, (w, h), 0).expect("should locate controller tooltip cards");
            assert!(cards.equipped.is_some(), "should locate both comparison cards in controller mode");
        }
    }

    #[test]
    fn either_equipment_column_alone_can_enable_scanning() {
        for bytes in [
            include_bytes!("../../../test/fixtures/controller-inventory.jpg").as_slice(),
            include_bytes!("../../../test/fixtures/controller-stash.jpg").as_slice(),
        ] {
            let mut image = image::load_from_memory(bytes).unwrap().into_rgba8();
            for pixel in image.pixels_mut() { pixel.0.swap(0, 2); }
            let (w, h) = (image.width() as usize, image.height() as usize);
            // Blank everything except one column, including the red page controls.
            for (near, far) in [(0.30, 0.49), (0.0, 0.12)] {
                let mut pixels = vec![0; w * h * 4];
                for y in h / 16..h * 2 / 3 {
                    let start = (y * w + w - (h as f32 * far) as usize) * 4;
                    let end = (y * w + w - (h as f32 * near) as usize) * 4;
                    pixels[start..end].copy_from_slice(&image.as_raw()[start..end]);
                }
                let class = ClassFrame::new(&pixels, w, h).unwrap();
                assert!(class.gear_column_visible());
                let frame = paragon::Frame { pixels: &pixels, width: w, height: h };
                assert_eq!(scene::classify(&frame, class), Scene::Equipment);
            }
        }
    }

    #[test]
    fn draw_position_is_checked_on_a_pause_or_release() {
        let now = Instant::now();
        let mut drag = DragSettle::default();
        drag.update((20, 30), true, now);
        assert!(!drag.ready(now + Duration::from_secs(1)));

        drag.update((100, 120), true, now + Duration::from_millis(10));
        assert!(!drag.ready(now + Duration::from_millis(50)));
        assert!(drag.ready(now + Duration::from_millis(75)));

        drag.update((102, 124), false, now + Duration::from_millis(80));
        assert!(!drag.ready(now + Duration::from_millis(119)));
        assert!(drag.ready(now + Duration::from_millis(120)));
    }
}

fn markers_moved(old: MatchResult, new: MatchResult, width: usize, height: usize) -> bool {
    if old.locked != new.locked || old.view != new.view || old.clip_rect != new.clip_rect {
        return true;
    }
    if !new.locked {
        return false;
    }

    let ratio = new.scale / old.scale;
    let dx = new.tx - old.tx * ratio;
    let dy = new.ty - old.ty * ratio;
    let right = dx + (ratio - 1.0) * width as f32;
    let bottom = dy + (ratio - 1.0) * height as f32;
    dx.abs().max(dy.abs()).max(right.abs()).max(bottom.abs()) >= 0.65
}

#[derive(Default)]
struct DragSettle {
    cursor: Option<(i32, i32)>,
    pressed: bool,
    check_at: Option<Instant>,
}

impl DragSettle {
    fn update(&mut self, cursor: (i32, i32), pressed: bool, now: Instant) {
        if self.pressed && self.cursor != Some(cursor) {
            self.check_at = Some(now + Duration::from_millis(65));
        }
        if self.pressed && !pressed && self.check_at.is_some() {
            self.check_at = Some(now + Duration::from_millis(40));
        }
        self.cursor = Some(cursor);
        self.pressed = pressed;
    }

    fn ready(&self, now: Instant) -> bool {
        self.check_at.is_some_and(|deadline| now >= deadline)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
    }

    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "--prepare-hellwyrm-index") {
        let dir = args.get(2).ok_or("missing atlas directory")?;
        hellwyrm::precompute(Path::new(dir))?;
        return Ok(());
    }
    // A retired diagnostic command must never start a live overlay.
    if args.iter().any(|arg| arg == "--verify") {
        return Err("--verify 已退役，请在源码根目录运行 ./test/overlay/Test-ReleaseChecks.ps1 -Contribution".into());
    }
    let data_dir = find_data_dir();
    let desktop_dir = args
        .iter()
        .position(|arg| arg == "--desktop")
        .and_then(|pos| args.get(pos + 1))
        .map(PathBuf::from);
    if let Some(home) = desktop_dir.as_deref().and_then(Path::parent) {
        telemetry::configure_desktop(home);
    }
    telemetry::event(Level::Info, "overlay_start", "Recognition engine started");
    let result = run_overlay(&args, &data_dir, desktop_dir);
    if let Err(error) = &result {
        telemetry::event(Level::Error, "overlay_failed", error);
    }
    telemetry::event(Level::Info, "overlay_exit", "Recognition engine stopped");
    telemetry::flush();
    result
}
