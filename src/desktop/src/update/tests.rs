use super::*;
use crate::selection_tests::TestHome;
use serde_json::json;

#[test]
fn pin_is_offline_and_scoped_to_the_installation() {
    let home = TestHome::new();
    let root = home.0.join("portable");
    let nested = root.join(STORE).join("a".repeat(32));
    let other = home.0.join("another");
    assert!(!pinned(&root, &home.0));
    pin(&root, &home.0, true).unwrap();
    assert!(pinned(&nested, &home.0));
    assert!(!pinned(&other, &home.0));
    pin(&nested, &home.0, false).unwrap();
    assert!(!pinned(&root, &home.0));
    fs::remove_dir(cache(&root, &home.0)).unwrap();
    fs::remove_dir(home.0.join("updates")).unwrap();
}

#[test]
fn new_panel_can_see_the_checkpoint_before_it_acknowledges_startup() {
    let home = TestHome::new();
    let root = home.0.join("portable");
    let id = "a".repeat(32);
    let store = root.join(STORE);
    let app = store.join(&id);
    fs::create_dir_all(&app).unwrap();
    fs::create_dir(root.join("bin")).unwrap();
    fs::write(root.join("HongHUD-D4.exe"), []).unwrap();
    fs::write(root.join("bin/HongHUD-Overlay.exe"), []).unwrap();
    let mut record =
        json!({"schema":1,"id":id,"current":VERSION,"previous":"base","version":"v1.2.3"});
    fs::write(app.join("recovery.json"), record.to_string()).unwrap();
    fs::write(app.join("approved"), []).unwrap();
    assert!(!activating(&app));
    assert_eq!(previous(&app, &home.0), None);
    fs::write(store.join(format!("{id}.pending")), &id).unwrap();
    assert!(activating(&app));
    let data = previous(&app, &home.0).unwrap();
    assert_eq!(data["version"], "v1.2.3");
    assert!(data["backupBytes"].is_null());
    fs::write(app.join("ready"), []).unwrap();
    assert!(!activating(&app));
    fs::write(store.join("active"), &id).unwrap();
    assert_eq!(previous(&app, &home.0), Some(data));
    for bad in [json!(".."), json!("bad-id"), json!(id)] {
        record["previous"] = bad;
        fs::write(app.join("recovery.json"), record.to_string()).unwrap();
        assert_eq!(previous(&app, &home.0), None);
    }
    assert_eq!(root.parent(), Some(home.0.as_path()));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn updater_messages_require_an_explicit_version_and_data_choice() {
    for invalid in [
        json!({"update":"install"}),
        json!({"update":"rollback","version":"v1.2.3"}),
        json!({"update":"rollback","data":true,"version":"v1.2.3","path":"folder"}),
        json!({"update":"check","data":true}),
        json!({"update":"pin","fixed":"no"}),
    ] {
        assert!(serde_json::from_value::<Request>(invalid).is_err());
    }
    assert!(stable("v0.0.1"));
    for invalid in ["v00.2.3", "v1.2.65536", "v1.2.3-test", "1.2.3", "v1.2"] {
        assert!(!stable(invalid));
    }
    let record = diagnostic(
        &json!({"source":"primary","stage":"download","received":812,"http":429,
        "code":"limited","message":"sensitive","url":"private","total":1000}),
    );
    assert!(record.contains("http=429") && record.contains("812/1000"));
    assert!(!record.contains("sensitive") && !record.contains("private"));
}
