//! Decisions shared by the live loop and deterministic offline replays.
use crate::{capture::CaptureScene, scene::Scene};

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
}

impl WorkMode {
    pub(crate) fn select(scene: Scene, active: bool, keep_paragon: bool) -> Self {
        if !active {
            return Self::Idle;
        }
        match scene {
            Scene::Temper => WorkMode::Temper,
            Scene::Equipment => WorkMode::Equipment,
            Scene::Warplan => WorkMode::Warplan,
            Scene::Expertise => WorkMode::Expertise,
            Scene::SoulShards => WorkMode::SoulShards,
            Scene::Mercenary => WorkMode::Mercenary,
            Scene::Talisman => WorkMode::Talisman,
            Scene::Assignment => WorkMode::Assignment,
            Scene::SkillTree(_) => WorkMode::SkillCandidate,
            Scene::Paragon(_) => WorkMode::Paragon,

            Scene::Idle | Scene::Unknown if keep_paragon => Self::Paragon,
            Scene::Idle | Scene::CharacterSelection | Scene::Disconnected | Scene::Unknown => {
                Self::Idle
            }
        }
    }
}

pub(crate) fn effective_visibility(requested: bool, valid: bool, has_targets: bool) -> bool {
    requested && valid && has_targets
}

#[cfg(test)]
mod tests;
