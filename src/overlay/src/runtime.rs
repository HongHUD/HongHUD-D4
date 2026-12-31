//! Decisions shared by the live loop and deterministic offline replays.
mod display;
mod live;
pub(crate) use live::run_overlay;
mod page;
mod panels;
pub(crate) use display::{Display, Publication};
pub(crate) mod schedule;
use crate::{capture::CaptureScene, scene::Scene};
pub(crate) use page::{Boundary, Jobs, Page};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WorkMode {
    #[default]
    Idle,
    Temper,
    Equipment,
    SkillCandidate,
    Paragon,
    Warplan,
    Expertise,
    SoulShards,
    Mercenary,
    Talisman,
    Assignment,
}

impl WorkMode {
    pub(crate) fn capture_scene(self) -> CaptureScene {
        match self {
            Self::Idle => CaptureScene::Idle,
            Self::Temper | Self::Assignment => CaptureScene::Warplan,
            Self::Equipment | Self::Talisman => CaptureScene::Equipment,
            Self::SkillCandidate | Self::Paragon => CaptureScene::Tree,
            Self::Warplan | Self::Expertise | Self::SoulShards | Self::Mercenary => {
                CaptureScene::Warplan
            }
        }
    }

    /// The fade probe starts a timer. Only evaluate it after a fresh observation
    /// or an explicit re-evaluation, and only when a board has become obscured.
    pub(crate) fn next(
        self,
        tracker: &crate::scene::SceneTracker,
        active: bool,
        fading: impl FnOnce() -> bool,
    ) -> Self {
        let keep = active
            && self == Self::Paragon
            && (tracker.changing_board_view() || (tracker.obscured() && fading()));
        Self::select(tracker.actionable(), active, keep)
    }

    fn select(scene: Scene, active: bool, keep_paragon: bool) -> Self {
        if !active {
            return Self::Idle;
        }
        match scene {
            Scene::Temper => WorkMode::Temper,
            Scene::Equipment => WorkMode::Equipment,
            Scene::Warplan => WorkMode::Warplan,
            Scene::Expertise | Scene::Mechanic(_) => WorkMode::Expertise,
            Scene::SoulShards => WorkMode::SoulShards,
            Scene::Mercenary => WorkMode::Mercenary,
            Scene::Talisman => WorkMode::Talisman,
            Scene::Assignment => WorkMode::Assignment,
            Scene::SkillTree(_) => WorkMode::SkillCandidate,
            Scene::Paragon(_) => WorkMode::Paragon,

            Scene::Idle | Scene::Unknown if keep_paragon => Self::Paragon,
            Scene::GameplayHud | Scene::WorldMap | Scene::Idle | Scene::CharacterSelection | Scene::Disconnected | Scene::Unknown => {
                Self::Idle
            }
        }
    }
}

/// Temporary unavailability must never overwrite an explicit desktop, F9 or tray choice.
#[derive(Clone, Copy)]
pub(crate) struct Visibility {
    requested: bool,
    available: bool,
}

impl Visibility {
    pub(crate) fn new(requested: bool) -> Self {
        Self {
            requested,
            available: true,
        }
    }
    pub(crate) fn request(&mut self, requested: bool) {
        self.requested = requested;
    }
    pub(crate) fn apply_selection(&mut self, requested: Option<bool>) {
        if let Some(requested) = requested {
            self.request(requested);
        }
    }
    pub(crate) fn requested(self) -> bool {
        self.requested
    }
    pub(crate) fn toggle(&mut self) {
        self.requested = !self.requested;
    }
    pub(crate) fn update(&mut self, valid: bool, has_targets: bool) {
        self.available = valid && has_targets;
    }
    pub(crate) fn enabled(self) -> bool {
        self.requested && self.available
    }
}

/// Derived once per selection. Consumers cannot add work to the capture loop by
/// re-reading a guide on each frame.
pub(crate) struct Plans {
    pub(crate) has_targets: bool,
    pub(crate) skill_tree: bool,
    pub(crate) guide_class: Option<crate::character_class::CharacterClass>,
    pub(crate) mechanics: crate::expertise::mechanics::Plan,
    pub(crate) recipes: crate::temper::Plan,
    pub(crate) artisan: crate::artisan::Plan,
    pub(crate) runes: Option<crate::rune_bag::Plan>,
    pub(crate) shards: Option<crate::expertise::soul_shards::Plan>,
    pub(crate) mercenary: Option<crate::mercenary_panel::Plan>,
    pub(crate) talisman: Option<std::sync::Arc<crate::talisman::Plan>>,
}

impl Plans {
    /// Page recognition is independent of the selected targets. In particular,
    /// enchantment slots can still use the skills page without a tree search.
    pub(crate) fn needs_page_reader(&self, scene: Scene) -> bool {
        use crate::character_class::CharacterClass;
        match scene {
            Scene::SkillTree(_) => self.skill_tree,
            Scene::Expertise => self.guide_class == Some(CharacterClass::Barbarian)
                && !self.mechanics.goals.is_empty(),
            Scene::Mechanic(_) => self.visible_mechanic(scene).is_some(),
            Scene::SoulShards => self.shards.is_some(),
            _ => true,
        }
    }

    pub(crate) fn mechanic_tab(&self) -> Option<crate::character_class::CharacterClass> {
        use crate::character_class::CharacterClass::*;
        self.guide_class.filter(|c| {
            !self.mechanics.goals.is_empty() && matches!(c, Druid | Necromancer | Rogue | Spiritborn | Paladin)
        })
    }

    /// A page cached across a selection change can only supply the same guide's tab.
    pub(crate) fn visible_mechanic(&self, scene: crate::scene::Scene) -> Option<crate::character_class::CharacterClass> {
        self.mechanic_tab().filter(|&target| scene == crate::scene::Scene::Mechanic(target))
    }

    pub(crate) fn new(build: &crate::BuildData, index: usize) -> Self {
        let variant = &build.variants[index];
        let mechanics = crate::expertise::mechanics::Plan::new(build, index);
        let runes = crate::rune_bag::Plan::new(build, index);
        let recipes = crate::temper::Plan::new(build, variant);
        let shards = crate::expertise::soul_shards::Plan::new(build, index);
        let mercenary = crate::mercenary_panel::Plan::new(build, index);
        let talisman = crate::talisman::Plan::new(build, index).map(std::sync::Arc::new);
        let has_targets = build.has_guidance(variant) || runes.is_some() || !mechanics.goals.is_empty()
            || shards.is_some()
            || mercenary.is_some()
            || talisman.is_some()
            || crate::skill_progress::assignment::available(variant);
        Self {
            has_targets,
            skill_tree: build.has_skill_targets(variant),
            guide_class: build.guide_class(),
            mechanics,
            recipes,
            artisan: crate::artisan::Plan::new(build, variant),
            runes,
            shards,
            mercenary,
            talisman,
        }
    }
}

#[cfg(test)]
mod scenarios;
#[cfg(test)]
mod tests;
