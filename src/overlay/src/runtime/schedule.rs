//! Per-tick scheduling. Only the owner of CardTask can update the scanner.
//! Additional consumers use CardReadings and cannot submit duplicate work.
use super::WorkMode;
use crate::{
    affix::{AffixScanner, EquipmentFocus},
    build_data::GearAffixes,
    capture::{CapturePace, CaptureStatus},
    character_class::{ClassFrame, ClassTracker},
    paragon::Frame,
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
    ready: bool,
}
impl Observations {
    pub(crate) fn remember_canvas(&mut self, frame: &Frame<'_>) {
        if self.ready {
            self.classes
                .remember_canvas(frame, self.scenes.actionable());
        }
    }

    pub(crate) fn reset_context(&mut self, surface_changed: bool) {
        if surface_changed {
            self.scenes = Default::default();
            self.classes.interrupt_sampling();
            self.ready = false;
        }
    }

    pub(crate) fn capture(
        &mut self,
        status: CaptureStatus,
        dimensions_match: bool,
    ) -> (bool, bool) {
        if self.ready && (!dimensions_match || matches!(status, CaptureStatus::Error)) {
            // Never combine a vote from before a capture fault with one after it.
            self.reset_context(true);
        }
        let fresh = dimensions_match && matches!(status, CaptureStatus::NewFrame);
        self.ready |= fresh;
        (fresh, self.ready)
    }
}

pub(crate) enum CardTask<'a> {
    Skip,
    Equipment(&'a [GearAffixes], EquipmentFocus),
    // Same worker and OCR checks as inventory. No bag pointer, cell cache,
    // scene inference or pre-warming just because gameplay is visible.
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
    pub(crate) fn route(
        mode: WorkMode,
        targets: &'a [GearAffixes],
        plan: Option<&'a Arc<talisman::Plan>>,
        frame: &Frame<'_>,
        pointer: (i32, i32),
        tracker: &crate::scene::SceneTracker,
        active: bool,
    ) -> Self {
        use crate::scene::{PanelInput, Scene};
        let scene = tracker.observed();
        let input = tracker.input;
        // First frame of a page or category change cannot reuse the previous
        // target via the otherwise independent global reader.
        if !active || scene.ends_character() || input == PanelInput::Uncertain
            || (tracker.needs_confirmation()
                && (input.masks_mouse() || matches!(scene, Scene::Equipment | Scene::Talisman)))
        {
            return Self::Skip;
        }
        let pointer = input.pointer(pointer);
        let wheel = plan.and_then(|p| p.focus_for(frame, pointer, input).map(|slot| (p, slot)));
        let task = Self::select(mode, targets, wheel).at_pointer(frame, pointer, tracker.gpu);
        // No unique controller focus must not fall through to global OCR.
        if input == PanelInput::Xbox && matches!(mode, WorkMode::Talisman | WorkMode::Equipment) {
            return task;
        }
        task.with_global(true, scene, targets)
    }

    pub(crate) fn select(
        mode: WorkMode,
        targets: &'a [GearAffixes],
        wheel: Option<(&'a Arc<talisman::Plan>, usize)>,
    ) -> Self {
        match mode {
            WorkMode::Equipment if !targets.is_empty() => Self::Equipment(targets, EquipmentFocus::default()),
            WorkMode::Talisman => wheel.map_or(Self::Skip, |(plan, slot)| Self::Talisman(plan, slot)),
            _ => Self::Skip,
        }
    }

    /// A visible bag or wheel is not itself a card owner. A chat link can
    /// be opened beside either. Only a specific equipped or wheel slot
    /// should take priority over the strict global equipment reader.
    pub(crate) fn at_pointer(
        self, frame: &Frame<'_>, (x, y): (i32, i32), gpu: Option<crate::capture::Evidence>,
    ) -> Self {
        let Self::Equipment(targets, _) = self else { return self };
        match EquipmentFocus::detect_with(frame.pixels, (frame.width, frame.height), x, Some(y), gpu) {
            EquipmentFocus::Empty => Self::Skip,
            focus => Self::Equipment(targets, focus),
        }
    }

    pub(crate) fn with_global(
        self,
        active: bool,
        scene: crate::scene::Scene,
        targets: &'a [GearAffixes],
    ) -> Self {
        if !active || scene.ends_character() {
            return Self::Skip;
        }
        if matches!(self, Self::Skip) && !targets.is_empty() {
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
            Self::Talisman(plan, slot) => {
                scanner.update_talisman_slot(frame.pixels, size, plan, Some(slot), fresh, trace_hover)
            }
            Self::Global(targets) => {
                scanner.update_global_at(frame.pixels, size, targets, pointer.0, fresh, trace_hover)
            }
            Self::Equipment(targets, focus) => {
                let origin = ClassFrame::new(frame.pixels, frame.width, frame.height)
                    .map_or(pointer, |mut class| {
                        class.gpu = gpu;
                        class.equipment_pointer(pointer)
                    });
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
        CaptureStatus::Error => 8,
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
        use crate::scene::Scene;
        for scene in [
            Scene::Idle,
            Scene::Unknown,
            Scene::Assignment,
            Scene::Warplan,
            Scene::Talisman,
        ] {
            assert!(matches!(
                CardTask::Skip.with_global(true, scene, targets),
                CardTask::Global(_)
            ));
            assert!(matches!(
                CardTask::Skip.with_global(false, scene, targets),
                CardTask::Skip
            ));
            assert!(matches!(
                CardTask::Skip.with_global(true, scene, &[]),
                CardTask::Skip
            ));
        }
        for scene in [Scene::Disconnected, Scene::CharacterSelection] {
            assert!(matches!(
                CardTask::Skip.with_global(true, scene, targets),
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
