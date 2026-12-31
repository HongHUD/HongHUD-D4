//! Read the target's static acquisition label, independent of the hovered item.
use super::{equipment::Item, BuildData, BuildVariant};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct Catalog {
    build: u32,
    sources: Vec<Source>,
}

#[derive(Deserialize)]
struct Source {
    #[serde(rename = "zhCN")]
    label: String,
    #[serde(default, rename = "Item")]
    items: HashMap<String, u32>,
    #[serde(default, rename = "Affix")]
    affixes: HashMap<String, u32>,
}

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let data: Catalog =
            serde_json::from_str(include_str!("../../../data/equipment-sources.json"))
                .expect("equipment acquisition data");
        assert_eq!(data.build, 74542);
        data
    })
}

fn label(item: &Item, key: &str) -> Option<&'static str> {
    let matched = |source: &&Source| match (item.sno_item, item.sno_affix) {
        (Some(sno), None) => source.items.get(key) == Some(&sno),
        (None, Some(sno)) => key
            .strip_prefix("Affix_")
            .is_some_and(|name| source.affixes.get(name) == Some(&sno)),
        _ => false,
    };
    catalog()
        .sources
        .iter()
        .find(matched)
        .map(|s| s.label.as_str())
}

impl BuildData {
    pub(crate) fn acquisition(&self, variant: &BuildVariant, target: usize) -> Option<String> {
        let (slot, raw) = variant.gear_source(target)?;
        let key = &raw["key"];
        if (key.as_str() == Some(slot) || key.as_u64().is_some_and(|n| slot.parse() == Ok(n)))
            && matches!(
                raw["type"].as_str(),
                Some("legendary" | "rare" | "magic" | "common")
            )
        {
            return Some("世界掉落".into());
        }
        let key = key.as_str()?;
        let source = label(variant.equipment(target)?, key)?;
        if raw["type"] == "uniqueItem"
            && raw["mythic"] == true
            && self
                .unique_item(key)
                .is_some_and(|item| item["isMythic"] == false)
        {
            return Some(format!("升级前 · {source}"));
        }
        Some(source.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_and_affix_require_the_exact_key_and_sno() {
        let mut checked = [0, 0];
        for source in &catalog().sources {
            assert!(!source.label.is_empty());
            for (key, &sno) in &source.items {
                let item = Item {
                    sno_item: Some(sno),
                    ..Default::default()
                };
                assert_eq!(label(&item, key), Some(source.label.as_str()));
                assert_eq!(label(&item, &format!("{key}_")), None);
                assert_eq!(label(&Item::default(), key), None);
                checked[0] += 1;
            }
            for (name, &sno) in &source.affixes {
                let key = format!("Affix_{name}");
                let item = Item {
                    sno_affix: Some(sno),
                    ..Default::default()
                };
                assert_eq!(label(&item, &key), Some(source.label.as_str()));
                assert_eq!(label(&item, name), None);
                assert_eq!(
                    label(
                        &Item {
                            sno_item: Some(sno),
                            ..Default::default()
                        },
                        &key
                    ),
                    None
                );
                checked[1] += 1;
            }
        }
        assert_eq!(checked, [374, 363]);
    }
}
