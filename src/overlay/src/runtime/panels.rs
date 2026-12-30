//! Synchronous panel readers. No window access or decisions about painting.
use super::{Page, Plans, WorkMode};
use crate::{
    character_class::CharacterClass, expertise, paragon::Frame, telemetry, warplan, BuildData,
};

#[derive(Default)]
pub(crate) struct Change {
    pub redraw: bool,
    pub activity: bool,
}
impl Change {
    fn update<T: PartialEq>(slot: &mut Option<T>, next: Option<T>, wake_on_loss: bool) -> Self {
        let redraw = *slot != next;
        let activity = redraw && (wake_on_loss || next.is_some());
        if redraw {
            *slot = next;
        }
        Self { redraw, activity }
    }
}
impl Page {
    // Entering a mode resets all page-local outputs, so only its reader runs.
    #[cfg(test)]
    pub(crate) fn read_panel(
        &mut self,
        frame: &Frame<'_>,
        build: &BuildData,
        index: usize,
        plans: &Plans,
        class: Option<CharacterClass>,
        scene: crate::scene::Scene,
        gpu: Option<crate::capture::Evidence>,
        branch: &mut super::schedule::BranchChange,
    ) -> Change {
        self.read_panel_with_gpu(frame, build, index, plans, class, scene, gpu, branch, None)
    }

    pub(crate) fn read_panel_with_gpu(
        &mut self,
        frame: &Frame<'_>,
        build: &BuildData,
        index: usize,
        plans: &Plans,
        class: Option<CharacterClass>,
        scene: crate::scene::Scene,
        gpu: Option<crate::capture::Evidence>,
        branch: &mut super::schedule::BranchChange,
        panel: Option<&crate::capture::panels::Evidence>,
    ) -> Change {
        match self.mode {
            WorkMode::Expertise => {
                let _probe = telemetry::span("expertise_probe");
                let weapon = expertise::read(frame, build, index, class);
                let other = plans.mechanics.visible(scene, class);
                let redraw = (self.expertise_view, self.panels.mechanic) != (weapon, other);
                (self.expertise_view, self.panels.mechanic) = (weapon, other);
                Change {
                    redraw,
                    activity: redraw,
                }
            }
            WorkMode::Warplan => {
                // The timeout only filters accidental clicks. It cannot turn
                // a cached pre-click page into evidence of the current branch.
                self.warplan_anchor_search = false;
                if !branch.can_read() {
                    return Change::default();
                }
                let _probe = telemetry::span("warplan_probe");
                let mut search = warplan::AnchorSearch::new(panel);
                let next = warplan::read_with_gpu(frame, build, &build.variants[index], &mut search);
                if !branch.accept(next.branch.as_deref()) {
                    return Change::default();
                }
                self.warplan_anchor_search = search.requested;
                let redraw = self
                    .warplan_view
                    .as_ref()
                    .is_none_or(|last| !last.same_display(&next));
                if redraw {
                    self.warplan_view = Some(next);
                }
                Change {
                    redraw,
                    activity: redraw,
                }
            }
            WorkMode::Assignment => {
                let _probe = telemetry::span("assignment_probe");
                let views = self.assignment_reader.views(
                    frame, build, index, class.map(|c| c.id()), gpu.and_then(|g| g.bar_pose),
                );
                let redraw = (self.panels.assignment, self.panels.arsenal) != views;
                (self.panels.assignment, self.panels.arsenal) = views;
                Change {
                    redraw,
                    activity: redraw && (views.0.is_some() || views.1.is_some()),
                }
            }
            WorkMode::Talisman => {
                let _probe = telemetry::span("talisman_probe");
                Change::update(
                    &mut self.panels.talisman,
                    plans.talisman.as_ref().and_then(|p| p.read_with_evidence(frame, gpu)),
                    false,
                )
            }
            WorkMode::SoulShards => {
                let _probe = telemetry::span("soul_shards_probe");
                Change::update(
                    &mut self.panels.shards,
                    plans.shards.and_then(|p| p.read(frame, class)),
                    true,
                )
            }
            WorkMode::Mercenary => {
                let _probe = telemetry::span("mercenary_probe");
                Change::update(
                    &mut self.panels.mercenary,
                    plans.mercenary.as_ref().and_then(|p| p.read(frame)),
                    false,
                )
            }
            WorkMode::Temper => {
                Change::update(&mut self.panels.temper, plans.recipes.read(frame), false)
            }
            WorkMode::Equipment => Change::update(
                &mut self.panels.runes,
                plans.runes.as_ref().and_then(|p| p.read_with_evidence(frame, gpu)),
                false,
            ),
            WorkMode::Idle | WorkMode::SkillCandidate | WorkMode::Paragon => Change::default(),
        }
    }
}
