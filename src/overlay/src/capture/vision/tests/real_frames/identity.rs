//! Static source checks. A visible class tab is not a confirmed page and a
//! solved tree is not a vote from another WGC frame.
use super::ClassFrame;
use crate::{
    character_class::{CharacterClass, PanelMatch},
    paragon::Frame,
    scene::Scene,
};

// Omitted fields are unlabelled. An explicit "None" means the reviewer
// requires abstention. Never let JSON null silently count as a negative.
#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Expected {
    emblem: Label,
    layout: Label,
    selected: Label,
    page: Label,
    tree: Label,
}

#[derive(Default, serde::Deserialize)]
#[serde(from = "String")]
pub(super) struct Label(Option<String>);

impl From<String> for Label {
    fn from(value: String) -> Self {
        Self(Some(value))
    }
}

impl Label {
    pub(super) fn check(
        &self,
        id: &str,
        source: &str,
        actual: Option<CharacterClass>,
        errors: &mut Vec<String>,
    ) {
        if let Some(want) = &self.0 {
            let got = actual.map_or("None", CharacterClass::id);
            if got != want {
                errors.push(format!("{id}: {source} expected {want}, got {got}"));
            }
        }
    }
}

pub(super) fn inspect(
    id: &str,
    frame: &Frame<'_>,
    detected: Scene,
    class: ClassFrame<'_>,
    expected: Option<Expected>,
    errors: &mut Vec<String>,
) -> serde_json::Value {
    let expected = expected.unwrap_or_default();
    let emblem = class.emblem_reading();
    let layout = class.equipment_class();
    let selected = class.selected_mechanic();
    let page = crate::expertise::confirmed(None, detected);
    let proof = PanelMatch::cold_start(frame, detected);
    let tree = proof.as_ref().map(|p| p.hero);
    let badge = emblem.as_ref().and_then(|e| e.accepted());
    for (name, label, actual) in [
        ("emblem", expected.emblem, badge),
        ("layout", expected.layout, layout),
        ("selected", expected.selected, selected),
        ("page", expected.page, page),
        ("tree", expected.tree, tree),
    ] {
        label.check(id, name, actual, errors);
    }
    serde_json::json!({
        "emblem":badge.map(CharacterClass::id), "emblem_match":emblem,
        "layout":layout.map(CharacterClass::id), "page":page.map(CharacterClass::id),
        "selected":selected.map(CharacterClass::id),
        "tree":tree.map(CharacterClass::id),
        "proof":proof.map(|p| serde_json::json!({"kind":p.kind(),"patches":p.patch_count()})),
    })
}
