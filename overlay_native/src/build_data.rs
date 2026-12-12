use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct BuildData {
    pub bd: String,
    #[serde(default)]
    pub source: Option<BuildSource>,
    #[serde(rename = "coreAffixes", default)]
    pub core_affixes: Vec<String>,
    #[allow(dead_code)]
    pub title: String,
    #[serde(rename = "class", default = "default_class")]
    pub class_name: String,
    #[serde(default)]
    pub hubs: Vec<BuildHub>,
    #[serde(rename = "paragonBoards", default)]
    pub paragon_boards: HashMap<String, ParagonDefinition>,
    #[serde(rename = "paragonCatalogComplete", default)]
    pub paragon_catalog_complete: bool,
    #[serde(rename = "affixVocabulary", default)]
    pub affix_vocabulary: Vec<String>,
    pub variants: Vec<BuildVariant>,
}

// v1 describes one public snapshot. The old display projections below are not
// reversible: e.g. a single label may refer to two different affix keys.
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct BuildSource {
    pub version: u32,
    pub revision: String,
    pub season: Option<u32>,
    pub channel: Option<String>,
    pub catalogs: HashMap<String, String>,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VariantSource {
    pub number: usize,
    pub name: Option<String>,
    // Preserve map keys, arrays (including duplicates), null and absent values.
    // Modules interpret their own fields only when needed, outside the frame loop.
    #[serde(flatten)]
    #[allow(dead_code)]
    pub fields: HashMap<String, serde_json::Value>,
}

fn default_class() -> String {
    "Barbarian".into()
}

#[derive(Debug, Clone, Deserialize)]
pub struct BuildHub {
    pub icon: u32,
    pub x: f32,
    pub y: f32,
    pub distinctive: bool,
    #[serde(default)]
    pub unique_icon: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BuildVariant {
    pub name: String,
    #[serde(default)]
    pub source: Option<VariantSource>,
    #[serde(rename = "totalPoints")]
    #[allow(dead_code)]
    pub total_points: u32,
    #[serde(default)]
    pub unmatched: u32,
    pub nodes: Vec<SkillNode>,
    #[serde(default)]
    pub paragon: Vec<ParagonBoard>,
    #[serde(rename = "paragonTopologyComplete", default)]
    pub paragon_topology_complete: bool,
    #[serde(rename = "gearAffixes", default)]
    pub gear_affixes: Vec<GearAffixes>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GearAffixes {
    pub slot: String,
    pub name: String,
    pub labels: Vec<String>,
    pub unresolved: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ParagonDefinition {
    pub name: String,
    pub cells: Vec<u8>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ParagonBoard {
    pub id: String,
    pub rotation: u8,
    pub selected: Vec<[u8; 2]>,
    pub glyphs: Vec<ParagonGlyph>,
    pub connection: Option<ParagonConnection>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ParagonConnection {
    pub parent: String,
    pub direction: [i32; 2],
}

#[derive(Debug, Clone, Deserialize)]
pub struct ParagonGlyph {
    pub cell: [u8; 2],
    pub name: String,
    pub rank: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SkillNode {
    pub id: u32,
    pub name: String,
    pub kind: String, // "skill" | "major" | "minor"
    pub points: u32,
    #[serde(rename = "maxRanks")]
    pub max_ranks: u32,
    pub x: f32,
    pub y: f32,
}

pub(crate) fn class_label(class: &str) -> &str {
    match class {
        "Barbarian" => "野蛮人",
        "Druid" => "德鲁伊",
        "Necromancer" => "死灵法师",
        "Rogue" => "游侠",
        "Sorcerer" => "巫师",
        "Spiritborn" => "魂灵师",
        "Paladin" => "圣骑士",
        "Warlock" => "术士",
        other => other,
    }
}

impl BuildData {
    pub fn class_label(&self) -> &str {
        class_label(&self.class_name)
    }

    pub fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let txt = fs::read_to_string(path)?;
        let data: BuildData = serde_json::from_str(&txt)?;
        data.validate()?;
        Ok(data)
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if !(1..=256).contains(&self.variants.len()) {
            return Err("配装方案数量无效");
        }
        if let Some(source) = &self.source {
            if source.version != 1 || source.revision.is_empty() || self.class_name.is_empty() {
                return Err("配装来源版本无效");
            }
            for (index, variant) in self.variants.iter().enumerate() {
                let original = variant.source.as_ref().ok_or("方案来源缺失")?;
                if original.number != index + 1
                    || original
                        .name
                        .as_deref()
                        .is_some_and(|name| !name.is_empty() && name != variant.name)
                {
                    return Err("方案顺序或名称不符");
                }
            }
        } else if self.variants.iter().any(|v| v.source.is_some()) {
            return Err("配装来源缺失");
        }
        if !self.hubs.is_empty()
            && (self.hubs.len() != 6 || !self.hubs.iter().any(|hub| hub.distinctive))
        {
            return Err("技能树定位模板不完整");
        }
        Ok(())
    }

    pub fn validate_selection(&self, index: usize) -> Result<(), &'static str> {
        self.validate()?;
        self.variants.get(index).ok_or("方案序号越界")?;
        Ok(())
    }
}
