use super::*;
use crate::selection_tests::{sample, TestHome};
use std::{
    env,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::Stdio,
};
use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{OpenProcess, WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_SYNCHRONIZE},
};

#[test]
fn startup_only_publishes_a_valid_selection_and_keeps_it_on_launch_failure() -> Result<()> {
    let home = TestHome::new();
    let mut engine = home.engine();
    assert!(engine.restore_startup()?.is_none());
    fs::write(home.0.join("last.json"), b"{")?;
    assert!(engine.restore_startup()?.is_none());
    assert_eq!(engine.revision, 0);
    let selection = engine.session.join(session::SELECTION_FILE);
    assert!(!selection.exists());

    let guide = sample();
    build_cache::remember(&home.0, &guide, 1)?;
    let expected = build_cache::startup(&home.0).unwrap().0;
    let ui_thread = std::thread::current().id();
    let (caller, restored) = engine.restore_during(|| Ok(std::thread::current().id()))?;
    assert_eq!(caller, ui_thread);
    assert_eq!(restored?.as_ref(), Some(&expected));
    assert_eq!(engine.saved_variant, Some(1));
    assert_eq!(engine.revision, 1);
    let request: Value = serde_json::from_slice(&fs::read(selection)?)?;
    assert_eq!(request["build"], expected);
    assert_eq!(request["variant"], 1);
    assert!(engine.start_error.is_some()); // No product executable in the test home.
    assert!(!engine.running() && engine.instance.is_none());
    Ok(())
}

#[test]
fn failed_startup_publication_keeps_the_previous_snapshot() -> Result<()> {
    let home = TestHome::new();
    let mut engine = home.engine();
    build_cache::remember(&home.0, &sample(), 1)?;
    let previous = fs::read(home.0.join("last.json"))?;
    fs::remove_dir(&engine.session)?;
    assert!(engine.restore_startup().is_err());
    assert_eq!(engine.revision, 0);
    assert_eq!(engine.saved_variant, None);
    assert_eq!(fs::read(home.0.join("last.json"))?, previous);
    assert!(!engine.running());
    Ok(())
}

#[test]
fn failed_window_creation_returns_after_the_startup_worker() -> Result<()> {
    let home = TestHome::new();
    let mut engine = home.engine();
    build_cache::remember(&home.0, &sample(), 0)?;
    let error = engine
        .restore_during::<()>(|| Err("panel unavailable".into()))
        .unwrap_err();
    assert_eq!(error.to_string(), "panel unavailable");
    assert_eq!(engine.revision, 1);
    assert_eq!(engine.saved_variant, Some(0));
    assert!(!engine.running());
    Ok(())
}

/// Spawn only this test, never the app. The inner process executes the same
/// join as the overlay. The outer test holds a separate wait-only handle to it.
#[test]
fn overlay_job_ends_with_desktop() -> Result<()> {
    const ROLE: &str = "HONGHUD_TEST_JOB_ROLE";
    const OWNER_ID: &str = "HONGHUD_TEST_JOB_ID";
    const READY: &str = "HONGHUD_TEST_JOB_READY";
    fn helper(role: &str, id: session::InstanceId, ready: &Path) -> io::Result<Child> {
        Command::new(env::current_exe()?)
            .args([
                "--exact",
                "engine::tests::overlay_job_ends_with_desktop",
                "--nocapture",
            ])
            .env(ROLE, role)
            .env(OWNER_ID, String::from(id))
            .env(READY, ready)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdout(Stdio::null())
            .spawn()
    }

    if let Ok(role) = env::var(ROLE) {
        let id = session::InstanceId::try_from(env::var(OWNER_ID)?)?;
        let ready = PathBuf::from(env::var_os(READY).unwrap());
        match role.as_str() {
            "desktop" => {
                let _directory = session::lock_directory(ready.parent().unwrap())?;
                let _owner = create_job(id)?;
                let mut overlay = helper("overlay", id, &ready)?;
                panic!("overlay exited before its owner: {}", overlay.wait()?);
            }
            "overlay" => {
                session_job::join(id)?;
                atomic_bytes(&ready, &std::process::id().to_le_bytes())?;
                // A failed test must not leave a long-lived helper.
                std::thread::sleep(Duration::from_secs(20));
                panic!("job did not end the overlay");
            }
            "duplicate" => {
                atomic_bytes(&ready, b"attempted")?;
                if session_job::join(id).is_ok() {
                    atomic_bytes(&ready, b"joined")?;
                }
            }
            "late" => assert!(session_job::join(id).is_err()),
            _ => panic!("unknown test role"),
        }
        return Ok(());
    }

    let home = TestHome::new();
    let ready = home.0.join("session/status.json");
    let id = session::InstanceId(GUID::new()?.to_u128());
    let mut desktop = helper("desktop", id, &ready)?;
    let attached = (|| -> Result<OwnedHandle> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready.exists() {
            if Instant::now() >= deadline || desktop.try_wait()?.is_some() {
                return Err("test child did not join the desktop job".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let pid = u32::from_le_bytes(fs::read(&ready)?.try_into().unwrap());
        if session::lock_directory(ready.parent().unwrap()).is_ok() {
            return Err("another writer acquired the live desktop directory".into());
        }
        // SAFETY: obtain a wait-only handle and transfer its ownership once.
        let child = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid)? };
        let owned = unsafe { OwnedHandle::from_raw_handle(child.0) };
        // Windows may terminate an over-limit applicant inside AssignProcessToJobObject.
        // Check its handshake and the original process independently of its exit code.
        let duplicate = home.0.join("session/selection.json");
        helper("duplicate", id, &duplicate)?.wait()?;
        if fs::read(duplicate)? != b"attempted" {
            return Err("a second overlay joined the same launch".into());
        }
        if unsafe { WaitForSingleObject(child, 0) } != WAIT_TIMEOUT {
            return Err("test child was not alive before the desktop exited".into());
        }
        Ok(owned)
    })();
    let terminated = desktop.kill(); // Deliberately bypass Drop and the stop file.
    desktop.wait()?;
    let child = attached?;
    terminated?;
    let wait = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), 5_000) };
    assert_eq!(wait, WAIT_OBJECT_0, "overlay survived its owner");
    drop(session::lock_directory(ready.parent().unwrap())?);
    // A late join must fail even if the previous PID is still observable.
    assert!(helper("late", id, &ready)?.wait()?.success());
    Ok(())
}

fn exited_helper(id: session::InstanceId) -> Result<Overlay> {
    let job = create_job(id)?;
    let mut child = Command::new(env::current_exe()?)
        .arg("--list")
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdout(Stdio::null())
        .spawn()?;
    assert!(child.wait()?.success());
    Ok(Overlay { child, _job: job })
}

fn tray_reply(engine: &Engine, guide: &Value, variant: usize) -> Value {
    serde_json::json!({
        "session_id":engine.instance, "revision":engine.revision,
        "bd":guide["bd"], "variant":variant, "state":"waiting_game",
        "visible":true, "visibility_requested":true,
        "quality":session::Quality { epoch:7, fresh:13, ..Default::default() }
    })
}

#[test]
fn rejected_selection_reports_the_error_without_counts_or_a_tray_change() -> Result<()> {
    let home = TestHome::new();
    let mut engine = home.engine();
    let guide = sample();
    engine.publish(&guide, Change::Guide(0))?;
    engine.remember(&guide, 0);
    let path = engine.session.join(session::STATUS_FILE);
    for variant in [1, 2] {
        let mut reply = tray_reply(&engine, &guide, variant);
        reply["error"] = "rejected".into();
        crate::atomic(&path, &reply)?;
        let status = engine.read_status(&guide).unwrap();
        assert_eq!(status["error"], "rejected");
        assert!(status.get("quality").is_none());
        assert_eq!(engine.saved_variant, Some(0));
    }
    crate::atomic(&path, &tray_reply(&engine, &guide, 1))?;
    assert_eq!(engine.read_status(&guide).unwrap()["quality"]["fresh"], 13);
    assert_eq!(engine.saved_variant, Some(1));
    Ok(())
}

#[test]
fn shutdown_keeps_the_unpolled_tray_choice_and_returns_its_counters_once() -> Result<()> {
    for sharing in [false, true] {
        let home = TestHome::new();
        let mut engine = home.engine();
        let guide = sample();
        engine.publish(&guide, Change::Guide(0))?;
        engine.remember(&guide, 0);
        let owner = engine.instance.unwrap();
        engine.overlay = Some(exited_helper(owner)?);
        let published = fs::read(engine.session.join(session::SELECTION_FILE))?;
        let mut reply = tray_reply(&engine, &guide, 1);
        if !sharing { reply.as_object_mut().unwrap().remove("quality"); }
        crate::atomic(&engine.session.join(session::STATUS_FILE), &reply)?;

        let final_counts = engine.shutdown(&guide);
        if sharing {
            let (id, quality) = final_counts.expect("last valid counters");
            assert_eq!((id, quality.epoch, quality.fresh), (owner, 7, 13));
        } else {
            assert!(final_counts.is_none());
        }
        assert_eq!(build_cache::startup(&home.0).unwrap().1, 1);
        assert_eq!(crate::shelf::open(&home.0, guide["bd"].as_str().unwrap()).unwrap().1, 1);
        assert_eq!(fs::read(engine.session.join(session::SELECTION_FILE))?, published);
        assert!(!engine.running() && engine.instance.is_none() && engine.start_error.is_none());
        assert!(engine.shutdown(&guide).is_none() && engine.read_status(&guide).is_none());
    }
    Ok(())
}

#[test]
fn shutdown_rejects_unbound_sources_revisions_and_invalid_final_replies() -> Result<()> {
    use serde_json::json;
    for case in ["session", "revision", "id", "platform", "source revision", "range", "error"] {
        let home = TestHome::new();
        let mut engine = home.engine();
        let mut guide = sample();
        engine.publish(&guide, Change::Guide(0))?;
        engine.remember(&guide, 0);
        engine.overlay = Some(exited_helper(engine.instance.unwrap())?);
        let mut reply = tray_reply(&engine, &guide, 1);
        match case {
            "session" => reply["session_id"] = json!(session::InstanceId(1)),
            "revision" => reply["revision"] = json!(0),
            "id" => reply["bd"] = json!(guide["bd"].as_str().unwrap().to_lowercase()),
            "platform" => guide["source"]["platform"] = json!("other"),
            "source revision" => guide["source"]["revision"] = json!("2"),
            "range" => reply["variant"] = json!(2),
            "error" => reply["error"] = json!("rejected"),
            _ => unreachable!(),
        }
        crate::atomic(&engine.session.join(session::STATUS_FILE), &reply)?;
        assert!(engine.shutdown(&guide).is_none(), "{case}");
        assert_eq!(build_cache::startup(&home.0).unwrap().1, 0, "{case}");
        assert!(!engine.running() && engine.instance.is_none());
    }
    Ok(())
}

#[test]
fn shutdown_respects_preference_edits_and_a_later_guide_switch() -> Result<()> {
    let home = TestHome::new();
    let mut engine = home.engine();
    let mut guide = sample();
    engine.publish(&guide, Change::Guide(0))?;
    engine.remember(&guide, 0);
    engine.overlay = Some(exited_helper(engine.instance.unwrap())?);
    let status = engine.session.join(session::STATUS_FILE);
    crate::atomic(&status, &tray_reply(&engine, &guide, 1))?;
    guide["coreAffixes"] = serde_json::json!(["力量"]);
    let index = engine.publish(&guide, Change::Preferences)?;
    engine.remember(&guide, index);
    assert_eq!((index, engine.revision, engine.variant_revision), (1, 2, 1));
    let stale = tray_reply(&engine, &guide, 0);
    // Same visible id, but the replacement came from a different source.
    let mut next = guide.clone();
    next["source"]["platform"] = serde_json::json!("other");
    engine.publish(&next, Change::Guide(1))?;
    engine.remember(&next, 1);
    assert!(engine.publish(&guide, Change::Preferences).is_err());
    assert_eq!((engine.revision, engine.variant_revision), (3, 3));
    crate::atomic(&status, &stale)?;
    assert!(engine.shutdown(&next).is_none());
    let saved: Value = serde_json::from_slice(&fs::read(home.0.join("last.json"))?)?;
    assert_eq!(saved["build"], next);
    assert_eq!(saved["variant"], 1);
    Ok(())
}

#[test]
fn observed_exit_retires_the_launch_before_restart() -> Result<()> {
    let home = TestHome::new();
    let mut engine = home.engine();
    let guide = sample();
    engine.publish(&guide, Change::Guide(0))?;
    engine.remember(&guide, 0);
    let first = engine.instance.unwrap();
    engine.overlay = Some(exited_helper(first)?);
    assert_eq!(
        create_job(first).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    let path = engine.session.join(session::STATUS_FILE);
    crate::atomic(
        &path,
        &serde_json::json!({
            "session_id":first, "revision":1, "bd":guide["bd"], "variant":1,
            "visible":false, "visibility_requested":false, "state":"idle",
            "quality":session::Quality { epoch:7, fresh:13, ..Default::default() },
            "hero":{"confirmed":true,"visit":1}
        }),
    )?;
    let exit = engine.poll_exit(&guide)?.unwrap();
    assert_eq!(exit.selected, Some(1));
    let (owner, sample) = exit.quality.expect("unpolled counters before F10");
    assert_eq!((owner, sample.epoch, sample.fresh), (first, 7, 13));
    assert_eq!(engine.saved_variant, Some(1));
    assert_eq!(build_cache::startup(&home.0).unwrap().1, 1);
    assert!(!home.0.join("character-guides.json").exists());
    assert!(engine.instance.is_none() && !engine.running());
    assert!(engine.poll_exit(&guide)?.is_none());
    assert!(engine.shutdown(&guide).is_none());
    assert!(engine.read_status(&guide).is_none());
    // Editing a preference after F10 must not restart a process. This test
    // home has no product executable, so any attempted start leaves an error.
    engine.select(&guide, Change::Preferences)?;
    assert!(engine.start_error.is_none() && !engine.running());
    assert_eq!(engine.saved_variant, Some(1));
    let published = || -> Result<Value> {
        Ok(serde_json::from_slice(&fs::read(
            home.0.join("session/selection.json"),
        )?)?)
    };
    assert_eq!(published()?["variant"], 1);
    engine.select(&guide, Change::Variant(0))?;
    assert!(engine.start_error.take().is_some() && engine.instance.is_none());
    let failed = published()?["session_id"].clone();
    assert_ne!(failed, serde_json::json!(first));
    engine.select(&guide, Change::Variant(1))?;
    assert!(engine.start_error.take().is_some());
    assert_ne!(failed, published()?["session_id"]);
    assert_eq!(
        (engine.key, engine.revision, engine.variant_revision),
        (1, 4, 4)
    );
    Ok(())
}

#[test]
fn exited_overlay_never_persists_stale_or_invalid_replies() -> Result<()> {
    let guide = sample();
    for (field, invalid) in [
        ("session_id", serde_json::json!(session::InstanceId(1))),
        ("revision", serde_json::json!(2)),
        (
            "bd",
            serde_json::json!(guide["bd"].as_str().unwrap().to_lowercase()),
        ),
        ("variant", serde_json::json!(2)),
        ("error", serde_json::json!("failed")),
    ] {
        let home = TestHome::new();
        let mut engine = home.engine();
        engine.publish(&guide, Change::Guide(0))?;
        engine.remember(&guide, 0);
        engine.overlay = Some(exited_helper(engine.instance.unwrap())?);
        let mut reply = tray_reply(&engine, &guide, 1);
        reply[field] = invalid;
        crate::atomic(&engine.session.join(session::STATUS_FILE), &reply)?;
        let exit = engine.poll_exit(&guide)?.unwrap();
        assert_eq!(exit.selected, None, "{field}");
        assert!(exit.quality.is_none(), "{field}");
        assert_eq!(engine.saved_variant, Some(0), "{field}");
        assert_eq!(build_cache::startup(&home.0).unwrap().1, 0, "{field}");
        assert!(!engine.running() && engine.instance.is_none());
    }
    Ok(())
}
