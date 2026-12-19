use super::{atomic_bytes, Engine, Value, STANDARD};
use base64::Engine as _;
use std::{fs, path::Path};

pub(super) fn clear(dir: &Path) {
    for index in 0..32 {
        let _ = fs::remove_file(dir.join(format!("target-{index}.card")));
    }
}

pub(super) fn save(engine: &Engine, build: &Value, cmd: &Value) {
    let Some(index) = cmd["index"].as_u64().filter(|&i| i < 32) else {
        return;
    };
    let Some(variant) = engine.saved_variant else {
        return;
    };
    if cmd["targetCard"] != engine.revision
        || cmd["variant"] != variant
        || !build["variants"][variant]["gearAffixes"][index as usize].is_object()
        || !cmd["rows"].as_array().is_some_and(|r| r.len() <= 64)
    {
        return;
    }
    let Ok(jpeg) = STANDARD.decode(cmd["jpeg"].as_str().unwrap_or_default()) else {
        return;
    };
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return;
    }
    let mut bytes = serde_json::json!({
        "revision":engine.revision, "variant":variant, "index":index, "rows":cmd["rows"]
    })
    .to_string()
    .into_bytes();
    bytes.push(b'\n');
    bytes.extend(jpeg);
    if let Err(error) = atomic_bytes(&engine.session.join(format!("target-{index}.card")), &bytes) {
        eprintln!("target card cache: {error}");
    }
}
