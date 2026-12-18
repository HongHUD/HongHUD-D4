//! Equipment for one build variant. Only the v1 adapter knows the source slot IDs.
use super::{BuildVariant, GearAffixes};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Armor {
    Helm,
    Chest,
    Gloves,
    Pants,
    Boots,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jewelry {
    Amulet,
    FirstRing,
    SecondRing,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Armor(Armor),
    Jewelry(Jewelry),
    // Includes off-hand implements. Position is independent of weapon type.
    Weapon(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aspect(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Primary {
    Legendary(Aspect),
    Unique { key: String, mythic: bool },
    // Older records without a discriminator must resolve unambiguously.
    Unspecified(String),
}

#[derive(Debug, Clone)]
pub struct Equipment {
    pub slot: Slot,
    pub name: String,
    pub item_type: Option<String>,
    pub power: Option<u32>,
    pub primary: Option<Primary>,
    pub transfigured: Option<Aspect>,
    pub horadric_key: Option<String>,
}

// Keep source identity separate from the model and OCR target order.
#[derive(Debug, Clone, Default)]
pub(super) struct Loadout {
    items: Vec<(&'static str, Equipment)>,
    targets: Vec<Option<usize>>,
}

impl BuildVariant {
    /// Includes named items that have no corresponding OCR target.
    pub(crate) fn equipped_items(&self) -> impl Iterator<Item = &Equipment> {
        self.loadout.items.iter().map(|(_, item)| item)
    }

    pub(crate) fn equipment(&self, target: usize) -> Option<&Equipment> {
        self.loadout.entry(target).map(|(_, item)| item)
    }
}

impl Loadout {
    pub(super) fn entry(&self, target: usize) -> Option<&(&'static str, Equipment)> {
        let index = self.targets.get(target).copied().flatten()?;
        self.items.get(index)
    }
}

const V1_SLOTS: [(&str, Slot); 12] = [
    ("0", Slot::Armor(Armor::Helm)),
    ("1", Slot::Armor(Armor::Chest)),
    ("2", Slot::Armor(Armor::Gloves)),
    ("3", Slot::Armor(Armor::Pants)),
    ("4", Slot::Armor(Armor::Boots)),
    ("5", Slot::Weapon(1)),
    ("6", Slot::Weapon(2)),
    ("8", Slot::Jewelry(Jewelry::Amulet)),
    ("9", Slot::Jewelry(Jewelry::FirstRing)),
    ("10", Slot::Jewelry(Jewelry::SecondRing)),
    ("12", Slot::Weapon(3)),
    ("13", Slot::Weapon(4)),
];

pub(super) fn v1_slot(key: &str) -> Option<Slot> {
    V1_SLOTS
        .iter()
        .find(|(id, _)| *id == key)
        .map(|(_, slot)| *slot)
}

fn from_v1(slot: Slot, raw: &Value) -> Option<Equipment> {
    let name = raw["name"].as_str().filter(|s| !s.is_empty())?;
    let primary = raw["key"]
        .as_str()
        .and_then(|key| match raw["type"].as_str() {
            Some("legendary") => Some(Primary::Legendary(Aspect(key.into()))),
            Some("uniqueItem") => Some(Primary::Unique {
                key: key.into(),
                mythic: raw["mythic"] == true,
            }),
            None => Some(Primary::Unspecified(key.into())),
            _ => None,
        });
    Some(Equipment {
        slot,
        name: name.into(),
        item_type: raw["itemType"].as_str().map(String::from),
        power: raw["itemPower"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&v| v != 0),
        primary,
        transfigured: raw["transfiguredAspect"].as_str().map(|k| Aspect(k.into())),
        horadric_key: raw["horadric"]["key"].as_str().map(String::from),
    })
}

impl BuildVariant {
    pub(super) fn import_v1_gear(&mut self, catalog: &Value) {
        let Some(gear) = self
            .source
            .as_ref()
            .and_then(|s| s.fields.get("gear"))
            .and_then(Value::as_object)
        else {
            return;
        };
        let targets = &mut self.gear_affixes;
        // Retain named items for the build even if the importer skipped their OCR rows.
        let items: Vec<_> = V1_SLOTS
            .into_iter()
            .filter_map(|(key, slot)| Some((key, from_v1(slot, gear.get(key)?)?)))
            .collect();
        let label_for = |key: &str, item: &Equipment| {
            let mods = &gear[key]["mods"];
            if !mods.is_null() && !mods.is_array() {
                return None;
            }
            match item.slot {
                Slot::Weapon(_) => catalog["types"][item.item_type.as_deref()?].as_str(),
                _ => catalog["slots"][key].as_str(),
            }
        };
        let mut loadout = Loadout {
            items,
            targets: vec![None; targets.len()],
        };
        let original_len = targets.len();
        // Numeric order matches read_build.js. Even an unpowered weapon
        // consumes its own target when multiple weapons share a name.
        for (index, (key, item)) in loadout.items.iter().enumerate() {
            let Some(label) = label_for(key, item) else {
                continue;
            };
            let raw = &gear[*key];
            if matches!(item.slot, Slot::Weapon(_)) {
                let rows = targets[..original_len]
                    .iter()
                    .filter(|t| t.slot == label && t.name == item.name)
                    .count();
                let candidates = loadout
                    .items
                    .iter()
                    .filter(|(k, other)| {
                        other.name == item.name && label_for(k, other) == Some(label)
                    })
                    .count();
                // An incomplete legacy projection cannot identify which hand was kept.
                if rows != 0 && rows != candidates {
                    continue;
                }
            }
            if let Some((origin, target)) =
                loadout
                    .targets
                    .iter_mut()
                    .zip(targets.iter_mut())
                    .find(|(origin, target)| {
                        origin.is_none() && target.slot == label && target.name == item.name
                    })
            {
                *origin = Some(index);
                target.item_power = item.power;
            } else if item.power.is_some() && raw["mods"].as_array().is_some_and(Vec::is_empty) {
                loadout.targets.push(Some(index));
                targets.push(GearAffixes {
                    slot: label.into(),
                    name: item.name.clone(),
                    labels: vec![],
                    unresolved: 0,
                    item_power: item.power,
                    effects: None,
                });
            }
        }
        self.loadout = loadout;
    }
}

#[cfg(test)]
mod tests {
    use super::super::BuildData;
    use super::*;
    use serde_json::json;

    fn imported(gear: Value, targets: Value, version: u32) -> BuildVariant {
        let raw = json!({
            "bd":"demo","title":"demo",
            "source":{"version":version,"revision":"1","catalogs":{},"issues":[]},
            "variants":[{"name":"a","totalPoints":0,"nodes":[],"gearAffixes":targets,
                "source":{"number":1,"gear":gear}}]
        });
        let mut data = serde_json::from_value::<BuildData>(raw)
            .unwrap()
            .with_item_power();
        data.variants.remove(0)
    }

    #[test]
    fn duplicate_weapons_keep_source_order_even_without_power() {
        let target = json!({"slot":"剑","name":"同名","labels":[],"unresolved":0});
        let gear = json!({
            "6":{"name":"同名","itemType":"Sword","itemPower":900,"type":"uniqueItem","key":"U","mythic":true},
            "5":{"name":"同名","itemType":"Sword","itemPower":0,"type":"legendary","key":"A","transfiguredAspect":"B"}
        });
        let v = imported(gear.clone(), json!([target, target]), 1);
        let first = v.equipment(0).unwrap();
        assert_eq!(first.slot, Slot::Weapon(1));
        assert_eq!(first.power, None);
        assert_eq!(first.primary, Some(Primary::Legendary(Aspect("A".into()))));
        assert_eq!(first.transfigured, Some(Aspect("B".into())));
        assert_eq!(
            v.equipment(1).unwrap().primary,
            Some(Primary::Unique {
                key: "U".into(),
                mythic: true
            })
        );
        assert_eq!(v.gear_affixes[1].item_power, Some(900));
        assert_eq!(v.gear_source(1), Some(("6", &gear["6"])));
        assert_eq!(v.source.unwrap().fields["gear"], gear);
    }

    #[test]
    fn missing_targets_and_unknown_types_do_not_shift_ring_positions() {
        let v = imported(
            json!({
                "0":{"name":"帽","itemPower":800,"mods":[]},
                "5":{"name":"新武器","itemType":"future","itemPower":900,"mods":[]},
                "9":{"name":"戒","itemPower":4294967296u64,"mods":[]},
                "10":{"name":"戒","itemPower":850,"mods":[],"type":"future","key":"X"},
                "99":{"name":"未知","itemPower":850,"mods":[]}
            }),
            json!([]),
            1,
        );
        let items: Vec<_> = v.equipped_items().collect();
        assert_eq!(items.len(), 4);
        assert_eq!(items[1].item_type.as_deref(), Some("future"));
        assert_eq!(items[2].slot, Slot::Jewelry(Jewelry::FirstRing));
        assert_eq!(items[2].power, None);
        assert_eq!(v.gear_affixes.len(), 2);
        assert_eq!(v.equipment(0).unwrap().slot, Slot::Armor(Armor::Helm));
        assert_eq!(
            v.equipment(1).unwrap().slot,
            Slot::Jewelry(Jewelry::SecondRing)
        );
        assert_eq!(v.equipment(1).unwrap().primary, None);
        assert_eq!(v.gear_source(1).unwrap().0, "10");
        assert!(v.equipment(2).is_none());
    }

    #[test]
    fn malformed_mods_cannot_steal_the_next_weapon_target() {
        let gear = json!({
            "5":{"name":"同名","itemType":"Sword","itemPower":800,"mods":{}},
            "6":{"name":"同名","itemType":"Sword","itemPower":900,"mods":[]}
        });
        let v = imported(
            gear,
            json!([{"slot":"剑","name":"同名","labels":[],"unresolved":0}]),
            1,
        );
        assert_eq!(v.gear_affixes.len(), 1);
        assert_eq!(v.gear_source(0).unwrap().0, "6");
        assert_eq!(v.equipment(0).unwrap().power, Some(900));
    }

    #[test]
    fn incomplete_weapon_projection_does_not_guess_a_hand() {
        let gear = json!({
            "5":{"name":"同名","itemType":"Sword2H","itemPower":800,"mods":[]},
            "6":{"name":"同名","itemType":"TwoHandedSword","itemPower":900,"mods":[]}
        });
        let v = imported(
            gear,
            json!([{"slot":"双手剑","name":"同名","labels":[],"unresolved":0}]),
            1,
        );
        assert_eq!(v.equipped_items().count(), 2);
        assert_eq!(v.gear_affixes.len(), 1);
        assert!(v.gear_source(0).is_none());
        assert_eq!(v.gear_affixes[0].item_power, None);
    }

    #[test]
    fn unsupported_source_does_not_guess_equipment_from_labels() {
        let v = imported(
            json!({"0":{"name":"帽","itemPower":800,"mods":[]}}),
            json!([{"slot":"头盔","name":"帽","labels":[],"unresolved":0}]),
            2,
        );
        assert!(v.equipment(0).is_none());
        assert_eq!(v.gear_affixes[0].item_power, None);
    }
}
