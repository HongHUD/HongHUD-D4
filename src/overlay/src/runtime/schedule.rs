//! Per-tick scheduling. Only the owner of CardTask can update the scanner.
//! Additional consumers use CardReadings and cannot submit duplicate work.
use super::WorkMode;
use crate::{
    affix::{AffixScanner, EquipmentFocus},
    build_data::GearAffixes,
    capture::{CapturePace, CaptureStatus},
    character_class::{ClassFrame, ClassTracker},
    paragon::Frame,
    scene::{PanelInput, Scene, SceneTracker},
    talisman,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Observations belong to the game surface, never to the selected guide.
/// A valid cached frame can retain a confirmed scene but cannot confirm a
/// pending one or start a fresh scan. A surface change invalidates both.
#[derive(Default)]
pub(crate) struct Observations {
    pub scenes: crate::scene::SceneTracker,
    pub classes: ClassTracker,
    pub warplan: BranchChange,
    ready: bool,
}
impl Observations {
    pub(crate) fn has_frame(&self) -> bool {
        self.ready
    }

    pub(crate) fn remember_canvas(&mut self, frame: &Frame<'_>) {
        if self.ready {
            self.classes
                .remember_canvas(frame, self.scenes.actionable());
        }
    }

    pub(crate) fn reset_context(&mut self, surface_changed: bool) {
        if surface_changed {
            self.scenes.interrupt();
            self.warplan = BranchChange::default();
            self.classes.interrupt_sampling();
            self.ready = false;
        }
    }

    pub(crate) fn capture(
        &mut self,
        status: CaptureStatus,
        dimensions_match: bool,
    ) -> (bool, bool) {
        if self.ready && (!dimensions_match || status.invalidates()) {
            // Never combine a vote from before a capture fault with one after it.
            self.reset_context(true);
        }
        let fresh = dimensions_match && matches!(status, CaptureStatus::NewFrame);
        self.ready |= fresh;
        (fresh, self.ready)
    }
}

/// A click invalidates the pixels of the old branch, even if F9 or a guide
/// switch resets the page worker before another capture arrives.
#[derive(Default)]
pub(crate) enum BranchChange {
    #[default]
    Clear,
    Waiting {
        old: Option<String>,
        until: Instant,
        unread: bool,
    },
}

impl BranchChange {
    pub(crate) fn leave(&mut self, branch: Option<String>, now: Instant) {
        *self = Self::Waiting {
            old: branch,
            until: now + Duration::from_millis(200),
            unread: false,
        };
    }

    // Only a new capture can end the click guard. If F9 hid the page while
    // it arrived, allow that post-click observation to be read on restore.
    pub(crate) fn observe(&mut self, scene: Scene, now: Instant) {
        if let Self::Waiting { until, unread, .. } = self {
            if scene != Scene::Warplan || now >= *until {
                *self = Self::Clear;
            } else {
                *unread = true;
            }
        }
    }

    pub(crate) fn can_read(&self) -> bool {
        !matches!(self, Self::Waiting { unread: false, .. })
    }

    pub(crate) fn accept(&mut self, branch: Option<&str>) -> bool {
        if let Self::Waiting { old, unread, .. } = self {
            if !std::mem::take(unread) || branch.is_none() || old.as_deref() == branch {
                return false;
            }
        }
        *self = Self::Clear;
        true
    }
}

/// One decision per tick, after input revocation and class observation. A
/// retained worker (e.g. a board in transition) is not permission to draw.
#[derive(Clone, Copy)]
pub(crate) struct FrameAccess<'a> {
    tracker: &'a SceneTracker,
    pub show: bool,
    active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardPolicy {
    Skip,
    PanelOnly,
    AllowGlobal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MapTask {
    Clear,
    Observe(Scene),
    Poll,
}

impl<'a> FrameAccess<'a> {
    pub(crate) fn new(tracker: &'a SceneTracker, enabled: bool, blocked: bool) -> Self {
        // Returning from selection/disconnect must not start a hidden global
        // job while the first new page is still waiting for confirmation.
        let restricted = tracker.exit_check_only();
        let show = crate::feedback::status_visible(tracker.stable(), enabled)
            && !tracker.awaiting_game()
            && (!restricted || tracker.observed() == Scene::WorldMap);
        Self {
            tracker,
            show,
            active: show && !blocked && !restricted,
        }
    }

    pub(crate) fn page(self) -> Scene {
        if self.active {
            self.tracker.actionable()
        } else {
            Scene::Idle
        }
    }

    pub(crate) fn next_mode(self, previous: WorkMode, fading: impl FnOnce() -> bool) -> WorkMode {
        previous.next(self.tracker, self.active, fading)
    }

    /// Map terrain is independent of the selected class. It can use direct
    /// HUD/map evidence, but never the historical scene behind a modal.
    pub(crate) fn map_task(self, enabled: bool, fresh: bool, recheck: bool) -> MapTask {
        let scene = self.tracker.observed();
        if !self.show || !enabled || !matches!(scene, Scene::WorldMap | Scene::GameplayHud) {
            MapTask::Clear
        } else if fresh || recheck {
            MapTask::Observe(scene)
        } else {
            MapTask::Poll
        }
    }

    /// The clock uses the same observed frame and session gate as terrain.
    /// A pending panel must hide a gameplay-only reminder on the first frame.
    pub(crate) fn show_boss(self, gameplay_only: bool) -> bool {
        self.show && !self.tracker.exit_check_only()
            && (!gameplay_only || self.tracker.observed() == Scene::GameplayHud)
    }

    pub(crate) fn card_policy(self) -> CardPolicy {
        let input = self.tracker.input;
        let bag = matches!(self.tracker.observed(), Scene::Equipment | Scene::Talisman);
        if !self.active
            || input == PanelInput::Uncertain
            || (self.tracker.needs_confirmation() && (input.masks_mouse() || bag))
        {
            CardPolicy::Skip
        } else if bag && input == PanelInput::Xbox {
            // No unique controller focus must not fall through to global OCR.
            CardPolicy::PanelOnly
        } else {
            CardPolicy::AllowGlobal
        }
    }

    /// A crafting sheet has its own current-frame evidence. Never read
    /// through a game tooltip or over an unrelated page's retained view.
    pub(crate) fn can_craft(self, mode: WorkMode, card_present: bool) -> bool {
        // A skipped scanner has no bounds even if a card covers the sheet.
        // Wait for a usable input and page before trusting an empty result.
        !card_present
            && self.card_policy() != CardPolicy::Skip
            && matches!(
                self.tracker.observed(),
                Scene::Equipment
                    | Scene::GameplayHud
                    | Scene::Idle
                    | Scene::Unknown
                    | Scene::Temper
            )
            && matches!(
                mode,
                WorkMode::Idle | WorkMode::Equipment | WorkMode::Temper
            )
    }

    pub(crate) fn skill_cursor(self, mouse: (i32, i32)) -> Option<(i32, i32)> {
        (matches!(self.page(), Scene::SkillTree(_)) && !self.tracker.input.masks_mouse())
            .then_some(mouse)
    }
}

pub(crate) enum CardTask<'a> {
    Skip,
    Equipment(&'a [GearAffixes], EquipmentFocus),
    // Same worker and OCR checks as inventory. No bag pointer, cell cache,
    // or scene inference. Only the optional GPU build may prime its models
    // on a fresh actionable HUD, after routing to actual gear targets.
    Global(&'a [GearAffixes]),
    Talisman(&'a Arc<talisman::Plan>, usize),
}

#[derive(Default)]
pub(crate) struct CardUpdate {
    pub changed: bool,
    pub recovered: bool,
    pub card_due: bool,
}

impl<'a> CardTask<'a> {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Equipment(..) => "equipment",
            Self::Global(..) => "global",
            Self::Talisman(..) => "talisman",
        }
    }

    pub(crate) fn route(
        access: FrameAccess<'_>,
        targets: &'a [GearAffixes],
        plan: Option<&'a Arc<talisman::Plan>>,
        frame: &Frame<'_>,
        pointer: (i32, i32),
    ) -> Self {
        let policy = access.card_policy();
        if policy == CardPolicy::Skip {
            return Self::Skip;
        }
        let tracker = access.tracker;
        let mode = WorkMode::select(access.page(), true, false);
        let input = tracker.input;
        let pointer = input.pointer(pointer);
        let wheel = plan
            .filter(|_| mode == WorkMode::Talisman)
            .and_then(|p| p.focus_for(frame, pointer, input).map(|slot| (p, slot)));
        Self::select(mode, targets, wheel)
            .at_pointer(frame, pointer, tracker.gpu)
            .with_global(policy, targets)
    }

    pub(crate) fn select(
        mode: WorkMode,
        targets: &'a [GearAffixes],
        wheel: Option<(&'a Arc<talisman::Plan>, usize)>,
    ) -> Self {
        match mode {
            WorkMode::Equipment if !targets.is_empty() => {
                Self::Equipment(targets, EquipmentFocus::default())
            }
            WorkMode::Talisman => {
                wheel.map_or(Self::Skip, |(plan, slot)| Self::Talisman(plan, slot))
            }
            _ => Self::Skip,
        }
    }

    /// A visible bag or wheel is not itself a card owner. A chat link can
    /// be opened beside either. Only a specific equipped or wheel slot
    /// should take priority over the strict global equipment reader.
    pub(crate) fn at_pointer(
        self,
        frame: &Frame<'_>,
        (x, y): (i32, i32),
        gpu: Option<crate::capture::Evidence>,
    ) -> Self {
        let Self::Equipment(targets, _) = self else {
            return self;
        };
        match EquipmentFocus::detect_with(
            frame.pixels,
            (frame.width, frame.height),
            x,
            Some(y),
            gpu,
        ) {
            EquipmentFocus::Empty => Self::Skip,
            focus => Self::Equipment(targets, focus),
        }
    }

    pub(crate) fn with_global(self, policy: CardPolicy, targets: &'a [GearAffixes]) -> Self {
        if policy == CardPolicy::Skip {
            return Self::Skip;
        }
        if policy == CardPolicy::AllowGlobal && matches!(self, Self::Skip) && !targets.is_empty() {
            return Self::Global(targets);
        }
        self
    }

    pub(crate) fn run(
        self,
        scanner: &mut AffixScanner,
        gpu: Option<crate::capture::Evidence>,
        frame: &Frame<'_>,
        pointer: (i32, i32),
        fresh: bool,
        trace_hover: Option<Instant>,
        pace: &mut CapturePace,
        now: Instant,
    ) -> CardUpdate {
        let size = (frame.width, frame.height);
        let before = scanner.scans_started();
        let equipment = matches!(self, Self::Equipment(..));
        let changed = match self {
            Self::Skip => {
                // A class conflict, capture loss or visibility change can
                // interrupt the global scanner without changing page mode.
                let changed = scanner.clear();
                scanner.retire_cancelled();
                return CardUpdate {
                    changed,
                    ..Default::default()
                };
            }
            Self::Talisman(plan, slot) => scanner.update_talisman_slot(
                frame.pixels,
                size,
                plan,
                Some(slot),
                fresh,
                trace_hover,
            ),
            Self::Global(targets) => {
                scanner.update_global_at(frame.pixels, size, targets, pointer.0, fresh, trace_hover,
                    gpu.map(|e| e.global_card).unwrap_or_default())
            }
            Self::Equipment(targets, focus) => {
                let origin = ClassFrame::new(frame.pixels, frame.width, frame.height).map_or(
                    pointer,
                    |mut class| {
                        class.gpu = gpu;
                        class.equipment_pointer(pointer)
                    },
                );
                scanner.update_equipment(frame, targets, focus, origin, fresh, trace_hover)
            }
        };
        let recovered = fresh
            && equipment
            && scanner.equipment_hover_empty()
            && pace.recover_equipment_hover(now);
        if fresh {
            if let Some(ready) = pace
                .equipment_hover_started()
                .and_then(|hover| scanner.hovered_card_ocr_ready(hover))
            {
                pace.observe_equipment_hover(now, ready);
            } else if !matches!(self, Self::Global(_)) && (changed || scanner.capture_activity(now))
            {
                pace.equipment_scan_activity(now);
            }
        }
        // A fresh global opening has no bag pointer to trigger confirmation.
        // Request only the next sample, capped by the scanner's opening
        // window. Do not rearm an active tree or speed up empty gameplay.
        let opening = fresh && matches!(self, Self::Global(_)) && scanner.capture_activity(now);
        let card_due = opening
            || (!matches!(self, Self::Talisman(..))
                && before != scanner.scans_started()
                && scanner.comparison_waiting_for_frame());
        CardUpdate {
            changed,
            recovered,
            card_due,
        }
    }
}

/// Shorter deadlines win. None of these hints start a second capture or
/// consume the fresh-frame allowance for a tooltip that is still opening.
#[derive(Default)]
pub(crate) struct CaptureHints {
    pub card_due: bool,
    pub map_interval: Option<Duration>,
    pub confirm_scene: bool,
    pub class_delay: Option<Duration>,
}
impl CaptureHints {
    pub(crate) fn apply(
        self,
        pace: &mut CapturePace,
        now: Instant,
        status: CaptureStatus,
        mode: WorkMode,
    ) {
        pace.sampled(now, status, mode.capture_scene());
        if self.card_due {
            pace.expedite(now, Duration::from_millis(34));
        }
        if let Some(interval) = self.map_interval.filter(|_| mode == WorkMode::Idle) {
            pace.expedite(now, interval);
        }
        if self.confirm_scene {
            pace.expedite_confirmation(now);
        }
        if let Some(delay) = self.class_delay {
            pace.expedite(now, delay);
        }
    }
}

pub(crate) fn wait(
    mode: WorkMode,
    status: CaptureStatus,
    map_poll: bool,
    tracking: bool,
) -> Duration {
    Duration::from_millis(match status {
        CaptureStatus::Error | CaptureStatus::InvalidFrame => 8,
        _ if mode == WorkMode::Idle && map_poll => 4,
        _ if mode == WorkMode::Idle => 16,
        CaptureStatus::Unchanged => 3,
        CaptureStatus::NewFrame if tracking => 1,
        CaptureStatus::NewFrame => 8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_main_probe_never_authorizes_a_global_reader() {
        let mut tracker = SceneTracker::default();
        tracker.gpu = Some(crate::capture::Evidence {
            exit_check_only: true,
            ..Default::default()
        });
        let access = FrameAccess::new(&tracker, true, false);
        assert!(!access.show && !access.show_boss(false));
        assert_eq!(access.card_policy(), CardPolicy::Skip);
        assert!(!access.can_craft(WorkMode::Idle, false));
        assert_eq!(access.next_mode(WorkMode::Paragon, || true), WorkMode::Idle);
        assert_eq!(access.map_task(true, true, false), MapTask::Clear);
        // A valid negative on a fresh primary pass retains normal chat-card policy.
        tracker.gpu = Some(crate::capture::Evidence::default());
        assert_eq!(FrameAccess::new(&tracker, true, false).card_policy(), CardPolicy::AllowGlobal);
    }

    #[test]
    fn map_uses_current_evidence_and_rechecks_only_after_a_reset() {
        for scene in [Scene::GameplayHud, Scene::WorldMap] {
            let mut tracker = SceneTracker::default();
            tracker.observe(scene);
            let access = FrameAccess::new(&tracker, true, true);
            assert_eq!(access.map_task(true, true, false), MapTask::Observe(scene));
            assert_eq!(access.map_task(true, false, false), MapTask::Poll);
            assert_eq!(access.map_task(true, false, true), MapTask::Observe(scene));
            assert_eq!(access.map_task(false, true, true), MapTask::Clear);
            assert_eq!(
                FrameAccess::new(&tracker, false, false).map_task(true, true, true),
                MapTask::Clear
            );
            tracker.observe(scene);
            tracker.observe(Scene::Equipment);
            assert_eq!(
                FrameAccess::new(&tracker, true, false).map_task(true, true, false),
                MapTask::Clear
            );
            tracker.observe(Scene::Disconnected);
            assert_eq!(
                FrameAccess::new(&tracker, true, false).map_task(true, false, true),
                MapTask::Clear
            );
        }
    }

    #[test]
    fn branch_click_outlives_a_guide_reset_but_not_a_new_surface() {
        let mut seen = Observations::default();
        let now = Instant::now();
        seen.warplan.leave(Some("old".into()), now);
        seen.reset_context(false);
        assert!(!seen.warplan.can_read());
        assert!(!seen.warplan.accept(Some("new")));
        seen.warplan.observe(Scene::Warplan, now);
        assert!(seen.warplan.can_read());
        assert!(!seen.warplan.accept(None));
        seen.warplan.observe(Scene::Warplan, now);
        assert!(!seen.warplan.accept(Some("old")));
        assert!(!seen.warplan.can_read());
        seen.warplan.observe(Scene::Warplan, now);
        seen.reset_context(false);
        assert!(seen.warplan.can_read());
        assert!(seen.warplan.accept(Some("new")));
        assert!(seen.warplan.can_read());
        seen.warplan.leave(None, now);
        seen.warplan
            .observe(Scene::Warplan, now + Duration::from_millis(200));
        assert!(seen.warplan.accept(None));
        seen.warplan.leave(None, now);
        seen.warplan.observe(Scene::GameplayHud, now);
        assert!(seen.warplan.can_read());
        seen.warplan.leave(None, now);
        seen.reset_context(true);
        assert!(seen.warplan.can_read());
    }

    #[test]
    fn deadlines_preserve_idle_backoff_and_take_the_earliest_legal_hint() {
        let now = Instant::now();
        for (mode, comparison, map, confirm, ms) in [
            (WorkMode::Idle, false, None, false, 96),
            (WorkMode::Idle, true, None, false, 34),
            (WorkMode::Idle, false, Some(42), true, 16),
            (WorkMode::Idle, false, Some(6), true, 6),
            (WorkMode::Equipment, false, Some(2), false, 70),
            (WorkMode::Equipment, true, None, false, 34),
            (WorkMode::Equipment, true, None, true, 16),
        ] {
            let mut pace = CapturePace::default();
            CaptureHints {
                card_due: comparison,
                map_interval: map.map(Duration::from_millis),
                confirm_scene: confirm,
                class_delay: None,
            }
            .apply(&mut pace, now, CaptureStatus::NewFrame, mode);
            assert!(
                !pace.ready(now + Duration::from_millis(ms - 1)),
                "{mode:?} {ms}"
            );
            assert!(pace.ready(now + Duration::from_millis(ms)), "{mode:?} {ms}");
        }
    }

    #[test]
    fn waiting_does_not_accelerate_capture_or_spin_on_failure() {
        use CaptureStatus::*;
        for (mode, status, map, tracking, ms) in [
            (WorkMode::Idle, Error, true, true, 8),
            (WorkMode::Equipment, InvalidFrame, true, true, 8),
            (WorkMode::Idle, NewFrame, false, false, 16),
            (WorkMode::Idle, Unchanged, true, false, 4),
            (WorkMode::Equipment, Unchanged, false, false, 3),
            (WorkMode::Equipment, NewFrame, false, false, 8),
            (WorkMode::SkillCandidate, NewFrame, false, true, 1),
            (WorkMode::Paragon, NewFrame, false, true, 1),
        ] {
            assert_eq!(wait(mode, status, map, tracking), Duration::from_millis(ms));
        }
    }

    #[test]
    fn global_cards_can_run_beside_panels_but_never_in_lobby_or_on_disconnect() {
        let gear: GearAffixes = serde_json::from_value(serde_json::json!({
            "slot":"护符","name":"测试","labels":[],"unresolved":0
        }))
        .unwrap();
        let targets = std::slice::from_ref(&gear);
        let policy = |scene, enabled| {
            let mut tracker = SceneTracker::default();
            tracker.observe(scene);
            tracker.observe(scene);
            FrameAccess::new(&tracker, enabled, false).card_policy()
        };
        for scene in [
            Scene::Idle,
            Scene::Unknown,
            Scene::GameplayHud,
            Scene::Assignment,
            Scene::Warplan,
            Scene::Talisman,
        ] {
            assert!(matches!(
                CardTask::Skip.with_global(policy(scene, true), targets),
                CardTask::Global(_)
            ));
            assert!(matches!(
                CardTask::Skip.with_global(policy(scene, false), targets),
                CardTask::Skip
            ));
            assert!(matches!(
                CardTask::Skip.with_global(policy(scene, true), &[]),
                CardTask::Skip
            ));
        }
        for scene in [Scene::Disconnected, Scene::CharacterSelection] {
            assert!(matches!(
                CardTask::Skip.with_global(policy(scene, true), targets),
                CardTask::Skip
            ));
        }
        assert!(matches!(
            CardTask::select(WorkMode::Equipment, targets, None),
            CardTask::Equipment(..)
        ));
        assert!(matches!(
            CardTask::select(WorkMode::Equipment, &[], None),
            CardTask::Skip
        ));
        for mode in [
            WorkMode::Idle,
            WorkMode::Talisman,
            WorkMode::Paragon,
            WorkMode::Temper,
            WorkMode::Assignment,
            WorkMode::Mercenary,
            WorkMode::SkillCandidate,
            WorkMode::Warplan,
            WorkMode::Expertise,
            WorkMode::SoulShards,
        ] {
            assert!(matches!(
                CardTask::select(mode, targets, None),
                CardTask::Skip
            ));
        }
    }
}

#[test]
fn same_surface_can_reuse_confirmed_context_but_not_advance_a_pending_scene() {
    use crate::scene::Scene;
    use CaptureStatus::*;
    let mut seen = Observations::default();
    for _ in 0..2 {
        assert_eq!(seen.capture(NewFrame, true), (true, true));
        seen.scenes.observe(Scene::Equipment);
    }
    seen.reset_context(false);
    for _ in 0..30 {
        assert_eq!(seen.capture(Unchanged, true), (false, true));
        assert_eq!(seen.scenes.actionable(), Scene::Equipment);
    }
    seen.scenes.observe(Scene::Temper);
    seen.reset_context(false);
    assert_eq!(seen.capture(Unchanged, true), (false, true));
    assert_eq!(seen.scenes.actionable(), Scene::Idle);
    for (status, dimensions, surface) in [
        (Unchanged, true, true),
        (NewFrame, false, false),
        (InvalidFrame, true, false),
        (Error, true, false),
    ] {
        seen.capture(NewFrame, true);
        seen.scenes.observe(Scene::Equipment);
        seen.scenes.observe(Scene::Equipment);
        seen.reset_context(surface);
        assert_eq!(seen.capture(status, dimensions), (false, false));
        assert_eq!(seen.capture(Unchanged, true), (false, false));
        assert_eq!(seen.scenes.actionable(), Scene::Unknown);
    }
}

#[test]
fn invalid_frame_revokes_access_without_releasing_the_lobby_guard() {
    use CaptureStatus::*;
    for scene in [Scene::CharacterSelection, Scene::Disconnected, Scene::Equipment] {
        let mut seen = Observations::default();
        seen.capture(NewFrame, true);
        seen.scenes.observe(scene);
        assert!(seen.has_frame());
        assert_eq!(seen.capture(InvalidFrame, true), (false, false));
        assert_eq!(seen.scenes.awaiting_game(), scene.ends_character());
        for status in [Unchanged, InvalidFrame, Error, Unchanged] {
            let (fresh, usable) = seen.capture(status, true);
            assert!(!fresh && !usable);
            let access = FrameAccess::new(&seen.scenes, usable, false);
            assert!(!access.show && access.page() == Scene::Idle);
            assert_eq!(access.card_policy(), CardPolicy::Skip);
            assert_eq!(access.map_task(true, fresh, true), MapTask::Clear);
        }
        assert_eq!(seen.capture(NewFrame, true), (true, true));
        seen.scenes.observe(Scene::Equipment);
        assert!(seen.scenes.needs_confirmation());
        assert_eq!(seen.scenes.actionable(), Scene::Idle);
    }
}

#[test]
fn mode_entry_keeps_the_active_tree_cadence_distinct_from_loop_wait() {
    let mut pace = CapturePace::default();
    let now = Instant::now();
    pace.wake();
    pace.activity(now, WorkMode::Paragon.capture_scene());
    CaptureHints::default().apply(&mut pace, now, CaptureStatus::NewFrame, WorkMode::Paragon);
    assert!(!pace.ready(now + Duration::from_millis(15)));
    assert!(pace.ready(now + Duration::from_millis(16)));
    assert_eq!(
        wait(WorkMode::Paragon, CaptureStatus::NewFrame, false, true),
        Duration::from_millis(1)
    );
}
