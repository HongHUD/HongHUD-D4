//! The selected class tab authenticates the page, not any individual choice.
//! Resolve only the current variant's catalog-backed choices. In particular,
//! the two Spirit Hall roles and the three minion groups are independent.
use crate::{
    build_data::{class_mechanics::definition, BuildData},
    character_class::{CharacterClass, ClassFrame},
    scene::Scene,
    scene_symbols,
};

mod evidence;
pub(crate) use evidence::{Evidence, Reader};

// Use the exact same footprint to guard the text underneath the optional
// side badge and to render it. Positions are in the right-anchored panel.
pub(crate) const BADGE_SIZE: i32 = 54;
pub(crate) const BADGE_FONT: i32 = 15;

pub(crate) fn badge_layout(
    width: i32,
    height: i32,
    index: usize,
    name: &str,
) -> [crate::matcher::RectI; 2] {
    use crate::matcher::RectI;
    let (scale, left) = crate::ui_layout::Anchor::Right.mapping(width, height);
    let x = if left + 1316. * scale >= 0. { 1464 } else { 1830 };
    let y = 376 + index as i32 * 108;
    let w = (name.chars().count() as i32 * BADGE_FONT + 20).clamp(90, 280);
    [
        RectI { x: x - BADGE_SIZE / 2, y: y - BADGE_SIZE / 2, w: BADGE_SIZE, h: BADGE_SIZE },
        RectI { x: x - w / 2, y: y + 31, w, h: 26 },
    ]
}

pub(crate) struct Goal {
    pub(crate) key: String,
    pub name: String,
    pub art: Option<String>,
    enchant_node: Option<u32>,
}

#[derive(Default)]
pub(crate) struct Plan {
    pub goals: std::sync::Arc<Vec<Goal>>,
}

fn art(build: &BuildData, key: &str) -> Option<String> {
    if let Some(id) = scene_symbols::power(key) {
        return Some(format!("scene-{id}"));
    }
    if build.class_name != "Sorcerer" {
        return None;
    }
    let skill = definition(&build.class_catalog["skills"], "Sorcerer", key)?;
    let icon = u32::try_from(skill["icon"].as_u64()?).ok()?;
    Some(format!("skill-{icon}"))
}

impl Plan {
    pub fn new(build: &BuildData, index: usize) -> Self {
        let Some(plan) = build.class_plan(index) else {
            return Self::default();
        };
        let goals = plan.choices
            .into_iter()
            .map(|choice| {
                let name = if choice.group.is_empty() {
                    choice.name.to_owned()
                } else {
                    format!("{} · {}", choice.group, choice.name)
                };
                let art = art(build, choice.key).filter(|k| scene_symbols::bytes(k).is_some());
                // keywordSkillId identifies the power, not the node. The
                // upgrades can share its display name but have different IDs.
                let enchant_node = choice.enchantment.and_then(|id| {
                    let skills = &build.class_catalog["skills"];
                    let row = definition(skills, "Sorcerer", choice.key)?;
                    let node = u32::try_from(row["node"].as_u64()?).ok()?;
                    let mut owners = skills.as_array()?.iter().filter(|s| {
                        s["char"] == "Sorcerer" && (s["id"] == id || s["node"] == node)
                    });
                    (row["id"] == id && owners.nth(1).is_none()).then_some(node)
                });
                Goal {
                    name,
                    art,
                    key: choice.key.to_owned(),
                    enchant_node,
                }
            })
            .collect();
        Self {
            goals: std::sync::Arc::new(goals),
        }
    }

    pub fn enchant_target(&self, node: &crate::build_data::SkillNode) -> bool {
        node.kind == "skill"
            && node.points > 0
            && self.goals.iter().any(|g| g.enchant_node == Some(node.id))
    }

    pub fn visible(&self, scene: Scene, class: Option<CharacterClass>) -> Option<CharacterClass> {
        // Use the authorized page. Reclassifying raw pixels here discards
        // the shoulder pair and can disagree with the current GPU observation.
        match scene {
            Scene::Mechanic(owner) if !self.goals.is_empty() && class == Some(owner) => Some(owner),
            _ => None,
        }
    }
}

pub(crate) fn page(frame: ClassFrame<'_>) -> Option<CharacterClass> {
    let class = frame.selected_mechanic()?;
    // Both have more precise readers that also handle covered content.
    (!matches!(class, CharacterClass::Barbarian | CharacterClass::Warlock)).then_some(class)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paragon::Frame;
    #[test]
    fn only_the_active_emblem_opens_the_mechanic_page() {
        for (name, expected) in [
            ("tab-paladin-oath-full", Some(CharacterClass::Paladin)),
            ("tab-paladin-tree", None),
            ("tab-paladin-bag", None),
            ("warlock-shards", None),
            ("expertise-current", None),
        ] {
            let mut im = image::open(format!("../../test/fixtures/class/{name}.png"))
                .unwrap()
                .into_rgba8();
            for p in im.pixels_mut() {
                p.0.swap(0, 2);
            }
            let f = Frame {
                pixels: &im,
                width: 2560,
                height: 1440,
            };
            let page = page(ClassFrame::new(f.pixels, f.width, f.height).unwrap());
            assert_eq!(page, expected, "{name}");
            assert_eq!(Plan::default().visible(page.map_or(Scene::Unknown, Scene::Mechanic), expected), None);
        }
    }
    #[test]
    #[ignore = "requires D4_IMPORT_EXPORT"]
    fn enchantments_only_light_selected_base_skills() {
        let mut total = 0;
        let mut sorcerer = 0;
        let dir = std::env::var_os("D4_IMPORT_EXPORT").unwrap();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|s| s != "json") {
                continue;
            }
            let sel: crate::desktop_session::Selection =
                serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            let build = sel.build;
            let plan = Plan::new(&build, sel.variant);
            let variant = &build.variants[sel.variant];
            let mut actual: Vec<_> = variant
                .nodes
                .iter()
                .filter(|n| plan.enchant_target(n))
                .map(|n| (n.kind.as_str(), n.name.as_str()))
                .collect();
            let mut expected = Vec::new();
            if build.class_name == "Sorcerer" {
                sorcerer += 1;
                for key in variant.source.as_ref().unwrap().fields["expertise"]
                    .as_array()
                    .unwrap()
                {
                    let skill = definition(
                        &build.class_catalog["skills"],
                        "Sorcerer",
                        key.as_str().unwrap(),
                    )
                    .unwrap();
                    expected.push(("skill", skill["name"].as_str().unwrap()));
                }
            }
            actual.sort_unstable();
            expected.sort_unstable();
            assert_eq!(actual, expected);
            total += 1;
        }
        println!("Sorcerer {sorcerer} / {total}");
        assert!(sorcerer > 0 && total > sorcerer);
    }

    #[test]
    #[ignore = "requires D4_IMPORT_EXPORT"]
    fn exported_goals_have_verified_artwork_for_their_class() {
        let mut classes = std::collections::BTreeMap::new();
        let mut missing = std::collections::BTreeSet::new();
        let dir = std::env::var_os("D4_IMPORT_EXPORT").unwrap();
        for entry in std::fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.extension().is_none_or(|s| s != "json") {
                continue;
            }
            let sel: crate::desktop_session::Selection =
                serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
            let b = sel.build.with_class_hints();
            let plan = Plan::new(&b, sel.variant);
            let expected = b.class_plan(sel.variant).map_or(0, |p| p.choices.len());
            assert_eq!(plan.goals.len(), expected);
            assert!(expected <= 5);
            for g in plan.goals.iter() {
                if g.art.is_none() {
                    missing.insert(g.key.clone());
                }
                *classes.entry(b.class_name.clone()).or_insert(0usize) += 1;
            }
        }
        println!("{classes:?}");
        assert!(missing.is_empty(), "{missing:?}");
        assert!(!classes.is_empty());
    }
}
