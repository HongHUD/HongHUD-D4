//! Input evidence belongs to one observed panel. Never use physical device
//! availability, cursor coordinates or a previous layout to resolve a conflict.
use super::{Scene, ViewKind};
use crate::{capture::prompts::Strip, character_class::ClassFrame};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum PanelInput {
    #[default]
    Outside,
    KeyboardMouse,
    Xbox,
    Uncertain,
}

impl PanelInput {
    pub(crate) fn detect(scene: Scene, class: ClassFrame<'_>) -> Self {
        let p = class.prompts();
        let bag = matches!(scene, Scene::Equipment | Scene::Talisman);
        let strips = match scene {
            Scene::Equipment | Scene::Talisman => [p.nav, p.bag, p.vendor],
            Scene::SkillTree(ViewKind::Panel) => [p.nav, p.tree, Strip::Absent],
            Scene::Paragon(field) if !field.full => [p.nav, p.tree, Strip::Absent],
            Scene::Warplan => [p.nav, p.vendor, Strip::Absent],
            Scene::Expertise | Scene::Mechanic(_) | Scene::Mercenary | Scene::SoulShards => {
                [p.nav, Strip::Absent, Strip::Absent]
            }
            // The old body can fade out before the new one is identifiable.
            // A complete strip can veto a stale cursor, never choose a page.
            Scene::Idle | Scene::Unknown | Scene::GameplayHud
                if [p.nav, p.bag, p.tree, p.vendor]
                    .iter()
                    .any(|s| s.center().is_some()) =>
            {
                return Self::Uncertain;
            }
            _ => return Self::Outside,
        };
        let xbox = strips.iter().any(|s| matches!(s, Strip::Xbox(_)));
        let close = class.mouse_close_visible();
        if xbox && (close || (bag && class.mouse_bag_visible())) {
            return Self::Uncertain;
        }
        // A residual gear column does not overrule a deselected main tab.
        if bag
            && p.nav.center().is_some()
            && p.bag.center().is_none()
            && !class.equipment_tab_selected()
        {
            return Self::Uncertain;
        }
        if xbox {
            return Self::Xbox;
        }
        if strips.contains(&Strip::Uncertain) {
            return Self::Uncertain;
        }
        if close
            || (bag && class.mouse_bag_visible())
            || (matches!(scene, Scene::SkillTree(_) | Scene::Paragon(_))
                && class.tree_mouse_controls())
            || (scene == Scene::Warplan && class.title_keycap())
        {
            Self::KeyboardMouse
        } else {
            Self::Uncertain
        }
    }

    pub(crate) fn masks_mouse(self) -> bool {
        matches!(self, Self::Xbox | Self::Uncertain)
    }

    pub(crate) fn pointer(self, mouse: (i32, i32)) -> (i32, i32) {
        if self.masks_mouse() {
            (-1, -1)
        } else {
            mouse
        }
    }
}
