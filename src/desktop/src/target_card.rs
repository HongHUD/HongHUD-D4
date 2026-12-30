use super::{atomic_bytes, Engine, Value};
use std::{fs, path::Path};
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE},
    },
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Message {
    #[serde(rename = "targetCard")]
    revision: u64,
    variant: usize,
    index: usize,
    grade: String,
    art: String,
    rows: Vec<Value>,
}

pub(super) fn ipc_limit() -> usize {
    128 * 1024
}

fn notify(dir: &Path) {
    let name = HSTRING::from(crate::card_event::event_name(dir));
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, &name) {
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

pub(super) fn clear(dir: &Path) {
    for index in 0..32 {
        let _ = fs::remove_file(dir.join(format!("target-{index}.card")));
    }
}

pub(super) fn save(engine: &Engine, build: &Value, cmd: &Message) {
    let index = cmd.index;
    let Some(variant) = engine.saved_variant else {
        return;
    };
    if cmd.revision != engine.revision
        || cmd.variant != variant
        || index >= 32
        || !build["variants"][variant]["gearAffixes"][index].is_object()
        || cmd.rows.len() > 64
    {
        return;
    }
    let bytes = serde_json::json!({
        "revision":engine.revision, "variant":variant, "index":index,
        "grade":cmd.grade, "art":cmd.art, "rows":cmd.rows,
        "slot":build["variants"][variant]["gearAffixes"][index]["slot"]
    })
    .to_string();
    if let Err(error) = atomic_bytes(
        &engine.session.join(format!("target-{index}.card")),
        bytes.as_bytes(),
    ) {
        eprintln!("target card cache: {error}");
    } else {
        notify(&engine.session);
    }
}
