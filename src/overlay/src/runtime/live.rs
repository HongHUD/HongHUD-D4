//! Production runtime. One iteration owns exactly one window decision and one
//! capture opportunity. Borrowed frame data cannot outlive that iteration.
mod controls;
mod presentation;
mod publication;
mod recognition;
mod sampling;
mod surface;

use super::{
    schedule::{FrameAccess, Observations},
    Jobs, Page, Plans,
};
use crate::{
    affix, affix_trace, artisan,
    capture::{
        self, primary_screen_size, CapturePace, CaptureStatus, GameWindows, ScreenCapturer,
        WindowTarget,
    },
    card_bench,
    character_class::{CharacterClass, ClassTracker},
    desktop_session::{BossBadge, DesktopSession, OverlayState, Selection},
    diagnostics_settings::Settings,
    expertise,
    feedback::Feedback,
    hero_select, load_skill_matcher,
    matcher::MatchResult,
    overlay::Direct2DOverlay,
    panel_text, paragon,
    rim_dump::RimDumper,
    scene::{PanelInput, SceneTracker},
    scene_report, skill_progress, skill_search,
    telemetry::{self, Level},
    warplan_trace, BuildData, Presentation,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use windows::Win32::Foundation::HWND;

/// The active selection and its desktop mailbox live across window changes.
struct Guide {
    desktop: Option<DesktopSession>,
    desktop_dir: Option<PathBuf>,
    assets: PathBuf,
    hub_dir: PathBuf,
    build: Arc<BuildData>,
    selection_key: String,
    // Report a rejected revision without marking it applied.
    revision: u64,
    applied_revision: u64,
    error: Option<String>,
    boss_poll: Option<i64>,
    boss_notice: Option<BossBadge>,
    last_state: Option<OverlayState>,
}

/// Sources are window-scoped. A guide change must not erase a confirmed class.
#[derive(Default)]
struct Surface {
    epoch: u64,
    snapshot_wait: Option<(Instant, u8)>,
    game_window: Option<HWND>,
    active_target: Option<WindowTarget>,
    capturer: ScreenCapturer,
    pixels: capture::ClientBuffer,
    failed: bool,
    observations: Observations,
    hero: hero_select::Reader,
    previous_hero: Option<hero_select::Details>,
    mismatch_since: Option<Instant>,
}

/// These three readers share the same invalidation boundaries, but the
/// character reader using the same OCR engine belongs to the surface.
struct Readers {
    ocr: Arc<panel_text::Engine>,
    crafting: artisan::Reader,
    investment: skill_progress::contribution::Reader,
    options: expertise::mechanics::Reader,
}

/// Reset page results and jobs together. Plans depend only on the current
/// guide and variant and survive a temporary loss of capture.
struct Work {
    plans: Plans,
    page: Page,
    jobs: Jobs,
    pace: CapturePace,
    readers: Readers,
    affix_trace: Option<affix_trace::AffixTrace>,
    traced_scans: u64,
}

struct Layer {
    overlay: Direct2DOverlay,
    first_submit: Option<(&'static str, telemetry::SampleTime)>,
    presentation: Presentation,
    presented: Option<(WindowTarget, MatchResult, bool)>,
    presented_feedback: Feedback,
    need_redraw: bool,
    last_hud_tick: Instant,
    reports: scene_report::Reporter,
    card_bench: Option<card_bench::Bench>,
    rim_dumper: Option<RimDumper>,
}

struct Live {
    work: Work,
    surface: Surface,
    windows: GameWindows,
    input_wake: capture::InputWake,
    layer: Layer,
    guide: Guide,
}

/// Poll results only. No per-tick field here can overwrite a user's F9 choice.
struct Controls {
    reset_context: bool,
    visible: bool,
    has_affix_targets: bool,
    recheck_map: bool,
    request_help: bool,
    settings: Settings,
}

#[derive(Clone, Copy)]
struct Active {
    target: WindowTarget,
    snapshot: bool,
    game_exited: bool,
}

/// Inputs observed before capture and the outcome of this single WGC poll.
struct Sample {
    active: Active,
    now: Instant,
    local: Option<(i32, i32)>,
    mouse_down: bool,
    button_changed: bool,
    previous_input: PanelInput,
    sampled: bool,
    slot_request: Option<affix::SlotRequest>,
    status: CaptureStatus,
    grab_timing: Option<(Instant, Instant)>,
    dimensions_match: bool,
}

/// Once the page is observed, the pointer may have changed owners even if
/// there has been no physical input. Consumers use this resolved input.
struct Evidence {
    new_frame: bool,
    usable: bool,
    previous_bar: Option<capture::BarPose>,
    pointer: (i32, i32),
    pressed: bool,
    button_changed: bool,
    game_class: Option<CharacterClass>,
    class_confirmed: bool,
    wrong_class: bool,
    blocked: bool,
    class_changed: bool,
}

impl Evidence {
    fn cursor(&self) -> (f32, f32) {
        (self.pointer.0 as f32, self.pointer.1 as f32)
    }
}

/// One immutable decision shared by readers, rendering, diagnostics and status.
struct Frame<'a> {
    sample: &'a Sample,
    evidence: &'a Evidence,
    access: FrameAccess<'a>,
    scenes: &'a SceneTracker,
    classes: &'a ClassTracker,
    pixels: &'a capture::ClientBuffer,
    capturer: &'a ScreenCapturer,
}

struct Cards {
    task: &'static str,
    equipment: bool,
    global: bool,
    panel: bool,
    changed: bool,
    due: bool,
}

impl Cards {
    fn equipment_or_global(&self) -> bool {
        self.equipment || self.global
    }
}

pub(crate) fn run_overlay(
    args: &[String],
    data_dir: &Path,
    desktop_dir: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut live = {
        let _startup = telemetry::span("hud_startup");
        Live::new(args, data_dir, desktop_dir)?
    };
    while let Some(controls) = live.guide.poll(&mut live.work, &mut live.layer) {
        // Only a supported foreground client can reach WGC or any reader.
        let Some(active) = live.foreground(&controls) else {
            continue;
        };
        let sample = live.sample(active, &controls);
        let evidence = live.observe(&sample, &controls);
        live.dispatch(&controls, &sample, &evidence);
    }
    Ok(())
}

impl Guide {
    /// The desktop writes its selection before spawning the overlay. Both
    /// launch paths have identical behavior after this first snapshot.
    fn initial(
        args: &[String],
        desktop: Option<&mut DesktopSession>,
    ) -> Result<Selection, Box<dyn std::error::Error>> {
        if let Some(session) = desktop {
            let selected = session.poll().ok_or("无法读取桌面端选择的配装")?;
            selected.build.validate_selection(selected.variant)?;
            return Ok(selected);
        }
        let path = args
            .windows(2)
            .find(|pair| pair[0] == "--build")
            .ok_or("请从桌面端选择攻略，或通过 --build 指定配装文件")?;
        Ok(Selection {
            session_id: None,
            variant_revision: None,
            build: BuildData::load(Path::new(&path[1]))?,
            build_key: "standalone".into(),
            revision: 0,
            variant: 0,
            visible: Some(true),
            affix_style: Default::default(),
        })
    }

    fn home(&self) -> Option<&Path> {
        self.desktop_dir.as_deref().and_then(Path::parent)
    }
}

impl Live {
    fn new(
        args: &[String],
        data_dir: &Path,
        desktop_dir: Option<PathBuf>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let selection_time = telemetry::start();
        let assets = data_dir.join("assets");
        let hub_dir = desktop_dir
            .as_deref()
            .and_then(Path::parent)
            .map(|path| path.join("hubs"))
            .unwrap_or_else(|| assets.clone());
        let map_dir = desktop_dir
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned);
        let mut desktop = desktop_dir
            .clone()
            .map(|dir| DesktopSession::for_launch(dir, args))
            .transpose()?;

        let Selection {
            build,
            build_key: selection_key,
            revision,
            variant: initial_variant,
            visible,
            affix_style: style,
            ..
        } = Guide::initial(args, desktop.as_mut())?;
        let build = Arc::new(
            build
                .with_item_power()
                .with_class_hints()
                .with_skill_plans(),
        );
        telemetry::elapsed("hud_startup_selection", selection_time);
        let matcher = {
            let _templates = telemetry::span("hud_startup_templates");
            load_skill_matcher(&assets, &hub_dir, &build)
        };
        let skill_search = skill_search::SkillSearch::new()?;
        let surface = Surface::default();
        let (sw, sh) = primary_screen_size();
        let variant_names = build.variants.iter().map(|v| v.name.clone()).collect();
        let rim_dumper = args
            .iter()
            .position(|arg| arg == "--rim-dump")
            .and_then(|pos| args.get(pos + 1))
            .map(PathBuf::from)
            // The desktop panel starts the engine itself, so it cannot pass a flag.
            .or_else(|| std::env::var_os("D4_RIM_DUMP").map(PathBuf::from))
            .and_then(|dir| RimDumper::new(&dir).ok());
        let mut overlay = {
            let _window = telemetry::span("hud_startup_window");
            Direct2DOverlay::new(sw as i32, sh as i32, variant_names)?
        };
        overlay.bind_target_cards(desktop.as_ref().and_then(DesktopSession::active_instance));
        if let Some(dir) = map_dir.as_deref() {
            let _map = telemetry::span("hud_startup_map");
            overlay
                .hellwyrm
                .set_options(telemetry::desktop_settings().hellwyrm);
            if let Err(e) = overlay.hellwyrm.start(dir, data_dir) {
                telemetry::event(Level::Warn, "hellwyrm_unavailable", e);
            }
        }
        overlay.variant_idx = initial_variant;
        overlay.visibility.request(visible.unwrap_or(true));
        overlay.affix_style = style;

        let _readers = telemetry::span("hud_startup_readers");
        let last_hud_tick = Instant::now();
        let input_wake = capture::InputWake::new();
        let warplan_trace = warplan_trace::Trace::open();
        let plans = Plans::new(&build, initial_variant);
        let ocr = panel_text::Engine::new(data_dir);
        let readers = Readers {
            crafting: artisan::Reader::new(ocr.clone()),
            ocr,
            investment: Default::default(),
            options: Default::default(),
        };
        let affix_trace = affix_trace::AffixTrace::open();
        let card_bench = card_bench::Bench::open();
        let mut paragon_guide = paragon::ParagonGuide::new(data_dir);
        paragon_guide.enable_background(build.clone(), overlay.variant_idx)?;
        let mut affix_scanner = affix::AffixScanner::new(data_dir, affix_trace.is_some());
        affix_scanner.apply_selection(
            &build,
            overlay.variant_idx,
            build.core_affixes.clone(),
            true,
        );
        Ok(Self {
            guide: Guide {
                desktop,
                desktop_dir,
                assets,
                hub_dir,
                selection_key,
                build,
                revision,
                applied_revision: revision,
                error: None,
                boss_poll: None,
                boss_notice: None,
                last_state: None,
            },
            surface,
            windows: GameWindows::watch(),
            input_wake,
            work: Work {
                plans,
                page: Page::default(),
                pace: CapturePace::default(),
                readers,
                jobs: Jobs {
                    matcher,
                    skills: skill_search,
                    paragon: paragon_guide,
                    cards: affix_scanner,
                    warplan_trace,
                },
                affix_trace,
                traced_scans: 0,
            },
            layer: Layer {
                overlay,
                first_submit: None,
                card_bench,
                rim_dumper,
                last_hud_tick,
                presentation: Presentation::default(),
                presented: None,
                presented_feedback: Feedback::default(),
                need_redraw: false,
                reports: scene_report::Reporter::default(),
            },
        })
    }
}
