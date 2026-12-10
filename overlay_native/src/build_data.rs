use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct BuildData {
    pub bd: String,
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
        if self.variants.is_empty() {
            return Err("Build has no variants");
        }
        if self.hubs.is_empty() && self.class_name != "Barbarian" {
            return Err("Build has no recognition templates for its class");
        }
        if !self.hubs.is_empty()
            && (self.hubs.len() != 6 || !self.hubs.iter().any(|hub| hub.distinctive))
        {
            return Err("Build has incomplete recognition templates");
        }
        Ok(())
    }
}
