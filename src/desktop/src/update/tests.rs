use super::*;
use crate::selection_tests::TestHome;
use serde_json::json;

#[test]
fn worker_receives_the_selected_source_and_the_official_fallback_boundary() {
    let home = TestHome::new();
    let root = home.0.join("portable");
    let cmd = script_command(&root, &home.0, "check", "").unwrap();
    let value = |name: &str| {
        cmd.get_envs()
            .find(|(key, _)| *key == name)
            .and_then(|(_, value)| value?.to_str())
    };
    let official = include_str!("official-base.txt").trim();
    assert_eq!(value("HUD_OFFICIAL_BASE"), Some(official));
    assert_eq!(
        value("HUD_BASE"),
        Some(option_env!("HONGHUD_UPDATE_BASE").unwrap_or(official))
    );
    fs::remove_dir_all(home.0.join("updates")).unwrap();
}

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
    fs::write(root.join("WebView2Loader.dll"), []).unwrap();
    fs::write(root.join("bin/HongHUD-Overlay.exe"), []).unwrap();
    let mut record = json!({"schema":1,"id":id,"current":VERSION,"previous":"base","version":"v1.2.3",
        "program":"A".repeat(64), "installed":"B".repeat(64), "data":"C".repeat(64)});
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
    fs::remove_file(root.join("WebView2Loader.dll")).unwrap();
    assert_eq!(previous(&app, &home.0), None);
    fs::write(root.join("WebView2Loader.dll"), []).unwrap();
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

#[test]
fn restart_needs_an_unused_ticket_for_this_stage() {
    let home = TestHome::new();
    let root = home.0.join("portable");
    let store = root.join(STORE);
    let id = "b".repeat(32);
    let stage = store.join(&id);
    fs::create_dir_all(&stage).unwrap();
    let pending = store.join(format!("{id}.pending"));
    for bad in ["", "../wrong", &"A".repeat(32), &id] {
        assert!(RestartTicket::open(&root, bad).is_err());
    }
    fs::write(&pending, "c".repeat(32)).unwrap();
    assert!(RestartTicket::open(&root, &id).is_err());
    fs::write(&pending, &id).unwrap();
    RestartTicket::open(&root, &id).unwrap().cancel();
    assert!(RestartTicket::open(&root, &id).is_err());
    assert!(!stage.join("approved").exists());
    fs::remove_file(stage.join("cancelled")).unwrap();
    let once = RestartTicket::open(&root, &id).unwrap();
    once.approve().unwrap();
    assert!(once.approve().is_err());
    assert!(RestartTicket::open(&root, &id).is_err());
    fs::remove_file(stage.join("approved")).unwrap();
    fs::write(store.join("active"), &id).unwrap();
    assert!(RestartTicket::open(&root, &id).is_err());
    assert_eq!(root.parent(), Some(home.0.as_path()));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_write_error_blocks_switch_until_the_latest_variant_is_on_disk() {
    let test = TestHome::new();
    let mut engine = test.engine();
    let guide = crate::selection_tests::sample();
    engine.remember(&guide, 0);
    let before = fs::read(test.0.join("last.json")).unwrap();
    let pending = test.0.join("last.pending");
    fs::create_dir(&pending).unwrap();
    engine.remember(&guide, 1);
    assert!(!engine.saved_for_switch(&guide));
    assert!(engine.cache_error.is_some());
    assert!(!engine.startup_saved(&Ok(Some(guide.clone()))));
    assert_eq!(fs::read(test.0.join("last.json")).unwrap(), before);
    fs::remove_dir(pending).unwrap();
    assert!(engine.saved_for_switch(&guide));
    assert!(engine.startup_saved(&Ok(Some(guide))));
    assert!(engine.startup_saved(&Ok(None)));
    assert!(!engine.startup_saved(&Err("failed to publish".into())));
    let (_, variant) = crate::build_cache::startup(&test.0).unwrap();
    assert_eq!(variant, 1);
}
