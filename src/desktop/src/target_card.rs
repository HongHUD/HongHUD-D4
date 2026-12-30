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
    // Trust the desktop's current launch only after validating the asynchronous
    // WebView reply. Revision numbers can repeat in a later desktop process.
    let mut card = serde_json::json!({
        "revision":engine.revision, "variant":variant, "index":index,
        "grade":cmd.grade, "art":cmd.art, "rows":cmd.rows,
        "slot":build["variants"][variant]["gearAffixes"][index]["slot"]
    });
    if let Some(instance) = engine.selection_instance() {
        card["session_id"] = serde_json::json!(instance);
    }
    let bytes = card.to_string();
    if let Err(error) = atomic_bytes(
        &engine.session.join(format!("target-{index}.card")),
        bytes.as_bytes(),
    ) {
        eprintln!("target card cache: {error}");
    } else {
        notify(&engine.session);
    }
}

#[test]
fn a_locked_previous_card_cannot_acquire_the_new_launch_identity() {
    use crate::{engine::Change, selection_tests::TestHome};
    use serde_json::json;
    use std::os::windows::fs::OpenOptionsExt;

    let home = TestHome::new();
    let guide = |id: &str| json!({"bd":id,"variants":[{"gearAffixes":[{"slot":"头盔"}]}]});
    let card: Message = serde_json::from_value(json!({
        "targetCard":1,"variant":0,"index":0,"grade":"rare","art":"",
        "rows":[{"kind":"title","runs":[["","标题"]]}]
    })).unwrap();
    let mut prior = home.engine();
    prior.publish(&guide("Ab"), Change::Guide(0)).unwrap();
    prior.saved_variant = Some(0);
    save(&prior, &guide("Ab"), &card);
    let file = prior.session.join("target-0.card");
    let owner = || serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap()["session_id"].clone();
    let original = owner();
    assert_eq!(original, json!(prior.selection_instance().unwrap()));
    // FILE_SHARE_READ allows the overlay to read the old bytes but blocks
    // both startup cleanup and an atomic replacement from the new desktop.
    let lock = fs::File::options().read(true).share_mode(1).open(&file).unwrap();
    let mut next = home.engine();
    clear(&next.session);
    next.publish(&guide("aB"), Change::Guide(0)).unwrap();
    next.saved_variant = Some(0);
    save(&next, &guide("aB"), &card);
    assert_eq!(owner(), original);
    let current = json!(next.selection_instance().unwrap());
    assert_ne!(original, current);
    drop(lock);
    save(&next, &guide("aB"), &card);
    assert_eq!(owner(), current);
    clear(&next.session);
}
