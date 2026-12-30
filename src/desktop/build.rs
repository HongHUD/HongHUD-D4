#[path = "../build-support/windows_brand.rs"]
mod windows_brand;

use std::{collections::HashSet, env, fs, path::PathBuf};

// Compile the same ordered, unmodified sources used by the browser preview and Node tests.
// The installed app never needs a JS toolchain or access to the source checkout.
fn embed_panel() {
    println!("cargo:rerun-if-changed=panel-scripts.txt");
    let manifest = fs::read_to_string("panel-scripts.txt").expect("read panel script order");
    let mut seen = HashSet::new();
    let mut scripts = Vec::new();
    for name in manifest.lines() {
        let stem = name.strip_prefix("panel/").unwrap_or(name).strip_suffix(".js");
        assert!(
            stem.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'-'))
                && seen.insert(name),
            "invalid or repeated panel script {name}"
        );
        let path = format!("web/{name}");
        println!("cargo:rerun-if-changed={path}");
        scripts.push(fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")));
    }
    assert_eq!(manifest.lines().last(), Some("panel.js"));
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("panel.js");
    fs::write(output, scripts.join("\n")).expect("write embedded panel");
}

fn main() {
    windows_brand::embed();
    embed_panel();
}
