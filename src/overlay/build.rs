// Embed just the local upgrade arms needed by the native matcher.
use serde_json::{json, Value};
use std::{collections::BTreeMap, env, fs, path::PathBuf};

mod shaders;
mod skill_canvas;
#[path = "../build-support/windows_brand.rs"]
mod windows_brand;

fn xy(pos: &Value) -> [f64; 2] {
    skill_canvas::projected(pos["x"].as_f64().unwrap(), pos["y"].as_f64().unwrap())
}

fn peer(edge: &Value, index: usize) -> Option<usize> {
    let a = edge["node1"].as_u64()? as usize;
    let b = edge["node2"].as_u64()? as usize;
    if a == index {
        Some(b)
    } else if b == index {
        Some(a)
    } else {
        None
    }
}

fn main() {
    windows_brand::embed();
    shaders::build();
    // Share the versioned tooltip glyphs without linking the desktop pack.
    let index = "../../data/panel-index.json";
    let pack = "../../data/panel.pack";
    println!("cargo:rerun-if-changed={index}");
    println!("cargo:rerun-if-changed={pack}");
    let assets: Value = serde_json::from_slice(&fs::read(index).unwrap()).unwrap();
    let bytes = fs::read(pack).unwrap();
    for (key, atlas, frame) in [
        ("card-greater", 48990, 2484882547u32),
        ("card-enhanced", 48990, 3898583345),
        ("card-temper-defensive", 48990, 724651577),
        ("card-temper-offensive", 48990, 416022053),
        ("card-temper-weapon", 48990, 3717525770),
        ("card-temper-resource", 48990, 591027816),
        ("card-temper-mobility", 48990, 1604205673),
        ("card-temper-utility", 48990, 432698484),
        ("card-temper-greater", 48990, 968938351),
        // Native centres corroborate the family only. The effect and host
        // must independently resolve to exactly one catalogue entry.
        ("gem-733033174", 339765, 733033174), // Item_Gem_Emerald_06
        ("gem-41568261", 339765, 41568261), // Item_Gem_Skull_04
        ("gem-41568262", 339765, 41568262), // Item_Gem_Skull_05
        ("gem-41568264", 339765, 41568264), // Item_Gem_Skull_07
        ("gem-2593128733", 339765, 2593128733), // Item_Gem_Ruby_05
        ("gem-2593128735", 339765, 2593128735),
        ("gem-2593128736", 339765, 2593128736),
    ] {
        let entry = &assets[key];
        assert_eq!(entry[2], format!("client/74542_Win64Client_3_3_1/{atlas}/{frame}"));
        let start = entry[0].as_u64().unwrap() as usize;
        let len = entry[1].as_u64().unwrap() as usize;
        fs::write(
            PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(key),
            &bytes[start..start + len],
        )
        .unwrap();
    }
    // Extract only the data needed for recognition. Avoid embedding
    // the desktop artwork metadata, item descriptions and roll tables twice.
    let panel = "../../data/panel-meta.json";
    println!("cargo:rerun-if-changed={panel}");
    let meta: Value = serde_json::from_slice(&fs::read(panel).unwrap()).unwrap();
    // Join the client's unambiguous recipe memberships to exact single-value
    // labels. The planner's placeholder rows (|~|) are not usable evidence.
    let mut temper_labels = std::collections::BTreeSet::new();
    for (key, group) in meta["temperGroups"].as_object().expect("temper groups") {
        let Some(tpl) = meta["rolls"][key]["tpl"].as_str() else { continue };
        let Some((value, label)) = tpl.trim_start_matches('+').split_once(']') else { continue };
        if !value.starts_with("[{VALUE") || value.contains("|~|") || label.contains('{') { continue; }
        let name: String = label.chars().filter(|c| c.is_alphabetic()).collect();
        if !name.is_empty() {
            temper_labels.insert((name, group.as_str().expect("recipe category"), value.contains('%')));
        }
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("temper-labels.json"),
        serde_json::to_vec(&temper_labels).unwrap(),
    ).unwrap();
    let mercenaries = meta.get("mercenaryCatalog").expect("mercenary catalog");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("mercenaries.json"),
        serde_json::to_vec(mercenaries).unwrap(),
    ).unwrap();
    let src = "../../data/skilltree_zhCN.json";
    println!("cargo:rerun-if-changed={src}");
    println!("cargo:rerun-if-changed=skill_canvas.rs");
    let data: Value = serde_json::from_slice(&fs::read(src).unwrap()).unwrap();
    let mut classes = BTreeMap::new();
    for (class, tree) in data.as_object().unwrap() {
        let nodes = tree["nodes"].as_array().unwrap();
        let mut entries = Vec::new();
        for (i, skill) in nodes.iter().enumerate() {
            let reward = &skill["reward"];
            if reward["id"].is_null() || !reward["mod"].is_null() {
                continue;
            }
            let origin = xy(&skill["pos"]);
            let relative = |pos: &Value| {
                let [x, y] = xy(pos);
                [x - origin[0], y - origin[1]]
            };
            let mut arms = Vec::new();
            for link in skill["connections"].as_array().into_iter().flatten() {
                let Some(j) = peer(link, i) else { continue };
                let junction = &nodes[j];
                if !junction["reward"].is_null() || junction["root"] == 1 {
                    continue;
                }
                let mut tips = Vec::new();
                for edge in junction["connections"].as_array().into_iter().flatten() {
                    let Some(k) = peer(edge, j) else { continue };
                    let tip = &nodes[k];
                    let Some(mod_id) = tip["reward"]["mod"].as_u64() else {
                        continue;
                    };
                    if tip["reward"]["id"] != reward["id"] {
                        continue;
                    }
                    let corners = edge["corners"].as_array();
                    let start = if edge["node1"].as_u64() == Some(j as u64) {
                        corners.and_then(|v| v.last())
                    } else {
                        corners.and_then(|v| v.first())
                    };
                    let segment_start = start.unwrap_or(&junction["pos"]);
                    tips.push(json!({
                        "from": relative(segment_start),
                        "to": relative(&tip["pos"]),
                        "diamond": mod_id >= 2_686_060_809u64,
                    }));
                }
                if !tips.is_empty() {
                    arms.push(tips);
                }
            }
            if arms.len() >= 2 {
                entries.push(json!({"center":origin,"arms":arms}));
            }
        }
        classes.insert(class, entries);
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("skill_arms.json"),
        serde_json::to_vec(&classes).unwrap(),
    )
    .unwrap();
}
