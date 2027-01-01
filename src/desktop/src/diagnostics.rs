mod worker;

use crate::diagnostics_log::{self, Events, Level};
use crate::diagnostics_settings::{
    self, Settings, Sharing, DETAILS_KEY, ENABLED_KEY, MAX_MB_KEY, QUALITY_KEY,
};
use serde_json::{json, Value};
use std::fmt::Display;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct Diagnostics {
    settings_path: PathBuf,
    log_path: PathBuf,
    hellwyrm_available: bool,
    settings: Settings,
    quality_started: bool,
    quality_stop_unsaved: bool,
    log: Option<worker::Writer>,
    events: Events,
}

impl Diagnostics {
    pub fn new(home: &Path, root: &Path, override_path: Option<&Path>) -> Self {
        let settings_path = home.join(diagnostics_settings::SETTINGS_FILE);
        // Relative overrides resolve against the same directory as the overlay's working directory.
        let log_path = root.join(diagnostics_settings::log_path(home, override_path));
        let settings = Settings::read(&settings_path).unwrap_or_else(|_| Settings {
            preference: Some(false),
            sharing: Sharing::Inactive.respect_stop(&settings_path),
            ..Settings::default()
        });
        let log = worker::Writer::start(log_path.clone(), settings_path.clone()).ok();
        Self {
            settings_path,
            log,
            log_path,
            hellwyrm_available: crate::hellwyrm_data::load(home, &root.join("data")).is_ok(),
            settings,
            quality_started: false,
            quality_stop_unsaved: false,
            events: Events::default(),
        }
    }

    fn enabled(&self) -> bool {
        self.settings.enabled()
    }

    pub fn record(&mut self, level: Level, event: &'static str, message: impl Display) {
        if !self.enabled() {
            return;
        }
        if let (Some(log), Some(row)) = (&self.log, self.events.accept(level, event, message)) {
            log.event(row);
        }
    }

    pub fn flush(&self) -> io::Result<()> {
        self.log.as_ref().ok_or(io::ErrorKind::BrokenPipe)?.flush()
    }

    pub fn directory(&self) -> Option<&Path> {
        self.log_path.parent()
    }

    pub fn sharing(&self) -> diagnostics_settings::Sharing {
        self.settings.sharing
    }

    // Only the desktop owning the profile can initialize this preference.
    // A missing key differs from an invalid setting or a changed notice.
    pub fn start_quality(&mut self) -> io::Result<()> {
        let Some(notice) = crate::quality::notice().and(diagnostics_settings::QUALITY_NOTICE) else {
            return Ok(());
        };
        self.start_default(notice)
    }

    fn start_default(&mut self, notice: &str) -> io::Result<()> {
        if self.sharing() != Sharing::Inactive || Sharing::blocked(&self.settings_path) {
            return Ok(());
        }
        let mut document = Settings::document(&self.settings_path)?;
        if !document.as_object().is_some_and(|fields| {
            fields.keys().all(|key| !key.eq_ignore_ascii_case(QUALITY_KEY))
        }) {
            return Ok(());
        }
        let epoch = new_epoch()?;
        document[QUALITY_KEY] = json!({"default_on":true, "notice":notice, "epoch":epoch});
        crate::atomic(&self.settings_path, &document)?;
        self.settings.sharing = Sharing::read(&document, Some(notice)).respect_stop(&self.settings_path);
        self.quality_started = self.sharing() == Sharing::Enabled(epoch);
        Ok(())
    }

    pub fn panel_state(&self, error: Option<String>) -> Value {
        let choice = match self.sharing() {
            Sharing::Inactive => None,
            Sharing::Declined => Some(false),
            Sharing::Enabled(_) => Some(true),
        };
        json!({"snapshotKey": self.settings.snapshot_key, "bossGameplayOnly": self.settings.boss_gameplay_only,
            "qualityNotice":crate::quality::notice(), "qualityChoice":choice,
            "qualityStarted":self.quality_started, "qualityStopUnsaved":self.quality_stop_unsaved,
            "alwaysShowDetails":self.settings.always_show_details, "enabled":self.enabled(), "maxMb":self.settings.max_mb,
            "hellwyrmAvailable":self.hellwyrm_available,
            "hellwyrmMinimap":self.settings.hellwyrm.minimap, "hellwyrmWorld":self.settings.hellwyrm.world,
            "path":self.log_path.to_string_lossy(), "error":error})
    }

    pub fn update(&mut self, command: &Value) -> Option<String> {
        let withdrawing = command[QUALITY_KEY] == false;
        if command.get(QUALITY_KEY).is_some() {
            self.quality_started = false;
        }
        if withdrawing {
            // An unrelated edit must never revive a setting we could not turn off on disk.
            self.settings.sharing = Sharing::Declined;
        }
        let next = match self.save(command) {
            Ok(next) => next,
            Err(_) if withdrawing => {
                let path = Sharing::stop_file(&self.settings_path);
                self.quality_stop_unsaved = false;
                return Some(match fs::File::create_new(path) {
                    Ok(_) => "已停止发送。设置文件暂时不可写，已单独保存停止选择。",
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists =>
                        "已停止发送。设置文件暂时不可写，已保留停止选择。",
                    Err(_) => {
                        self.quality_stop_unsaved = true;
                        "本次运行已停止发送，但未能保存选择。请在重启前恢复写入权限，点「重新保存关闭选择」。"
                    }
                }.into());
            }
            Err(error) => return Some(format!("无法保存设置（{error}）")),
        };
        self.quality_stop_unsaved = false;
        let old_max = self.settings.max_mb;
        let was_enabled = self.enabled();
        self.settings = next;
        let enabled = self.enabled();
        let changed = old_max != next.max_mb || was_enabled != enabled;
        let record = if changed && (was_enabled || enabled) {
            self.events = Events::default();
            let mut record = diagnostics_log::record(
                Level::Info,
                "diagnostics_settings_changed",
                "Diagnostic logging settings changed",
            );
            record["enabled"] = json!(enabled);
            record["max_mb"] = json!(next.max_mb);
            Some(record)
        } else if command.get(MAX_MB_KEY).is_some() {
            None
        } else {
            return None;
        };
        self.log.as_ref().ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))
            .and_then(|writer| writer.change(record))
            .err()
            .map(|error| format!("设置已保存，日志暂时无法更新（{error}）"))
    }

    fn save(&self, command: &Value) -> io::Result<Settings> {
        let enabled = command
            .get(ENABLED_KEY)
            .map(|value| {
                value
                    .as_bool()
                    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "无效的日志开关"))
            })
            .transpose()?;
        let max_mb = command
            .get(MAX_MB_KEY)
            .map(|value| {
                diagnostics_settings::valid_max_mb(value).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "无效的日志大小上限")
                })
            })
            .transpose()?;
        let mut document = Settings::document(&self.settings_path)?;
        if let Some(value) = command.get(QUALITY_KEY) {
            let active = value.as_bool().ok_or(io::ErrorKind::InvalidInput)?;
            document[QUALITY_KEY] = if active {
                if crate::quality::notice().is_none() {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "此版本未配置统计接收服务"));
                }
                // A new epoch separates pending work before and after an off/on cycle.
                let epoch = match self.sharing() {
                    Sharing::Enabled(n)
                        if Sharing::read(&document, diagnostics_settings::QUALITY_NOTICE)
                            .respect_stop(&self.settings_path) == self.sharing() => n,
                    _ => new_epoch()?,
                };
                json!({"enabled":true, "notice":diagnostics_settings::QUALITY_NOTICE, "epoch":epoch})
            } else {
                json!({"enabled":false})
            };
        } else if self.sharing() == Sharing::Declined {
            document[QUALITY_KEY] = json!({"enabled":false});
        }
        if let Some(value) = command.get(diagnostics_settings::SNAPSHOT_KEY) {
            let key = diagnostics_settings::snapshot_key(value).ok_or_else(||
                io::Error::new(io::ErrorKind::InvalidInput, "无效的诊断快捷键"))?;
            document[diagnostics_settings::SNAPSHOT_KEY] = json!(key);
        }
        for key in [diagnostics_settings::MINI_KEY, diagnostics_settings::WORLD_KEY,
                    diagnostics_settings::BOSS_PLAY_KEY] {
            if let Some(value) = command.get(key) {
                let checked = value.as_bool().ok_or_else(||
                    io::Error::new(io::ErrorKind::InvalidInput, "无效的显示开关")
                )?;
                document[key] = json!(checked);
            }
        }
        if let Some(details) = command.get(DETAILS_KEY) {
            document[DETAILS_KEY] = json!(details.as_bool().ok_or_else(||
                io::Error::new(io::ErrorKind::InvalidInput, "无效的装备对照开关")
            )?);
        }
        if let Some(enabled) = enabled {
            document[ENABLED_KEY] = json!(enabled);
        }
        if let Some(max_mb) = max_mb {
            document[MAX_MB_KEY] = json!(max_mb);
        }
        crate::atomic(&self.settings_path, &document)?;
        if command[QUALITY_KEY] == true {
            match fs::remove_file(Sharing::stop_file(&self.settings_path)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let mut settings = Settings::from_document(&document);
        settings.sharing = settings.sharing.respect_stop(&self.settings_path);
        Ok(settings)
    }
}

fn new_epoch() -> io::Result<u64> {
    // Zero is reserved for disabled counters. This value never leaves the machine.
    let epoch = windows::core::GUID::new().map_err(io::Error::other)?.to_u128() as u64;
    if epoch == 0 {
        return Err(io::Error::other("无法生成统计状态编号"));
    }
    Ok(epoch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_reporting_starts_once_and_preserves_other_preferences() {
        for existing in [None, Some(json!({(ENABLED_KEY):false, "extra":{"x":17}}))] {
            let dir = crate::selection_tests::TestHome::new();
            let path = dir.0.join(diagnostics_settings::SETTINGS_FILE);
            if let Some(doc) = &existing {
                crate::atomic(&path, doc).unwrap();
            }
            let mut state = Diagnostics::new(&dir.0, &dir.0, None);
            state.start_quality().unwrap(); // No configured receiver in unit tests.
            assert_eq!(path.is_file(), existing.is_some());
            assert_eq!(state.sharing(), Sharing::Inactive);
            state.start_default("one").unwrap();
            let Sharing::Enabled(epoch) = state.sharing() else { panic!("default off") };
            assert_ne!(epoch, 0);
            assert_eq!(state.panel_state(None)["qualityStarted"], true);
            assert_eq!(state.enabled(), existing.is_none());
            let mut saved = Settings::document(&path).unwrap();
            assert_eq!(Sharing::read(&saved, Some("one")), state.sharing());
            assert_eq!(Sharing::read(&saved, Some("two")), Sharing::Inactive);
            assert_eq!(Sharing::read(&saved, None), Sharing::Inactive);
            let quality = saved.as_object_mut().unwrap().remove(QUALITY_KEY).unwrap();
            assert_eq!(quality, json!({"default_on":true,"notice":"one","epoch":epoch}));
            assert_eq!(saved, existing.unwrap_or_else(|| json!({})));

            // A new process must neither repeat the announcement nor manufacture consent.
            let mut reopened = Diagnostics::new(&dir.0, &dir.0, None);
            reopened.start_default("one").unwrap();
            assert!(!reopened.quality_started);
            assert_eq!(Settings::document(&path).unwrap()[QUALITY_KEY], quality);
            assert!(state.update(&json!({(QUALITY_KEY):false})).is_none());
            assert_eq!(state.panel_state(None)["qualityStarted"], false);
            assert_eq!(state.sharing(), Sharing::Declined);
            assert!(state.update(&json!({(DETAILS_KEY):false})).is_none());
            let mut after = Diagnostics::new(&dir.0, &dir.0, None);
            after.start_default("two").unwrap();
            assert_eq!(after.sharing(), Sharing::Declined);
            assert_eq!(Settings::document(&path).unwrap()[QUALITY_KEY], json!({"enabled":false}));
            fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    fn defaults_never_overwrite_a_stop_marker_a_previous_choice_or_damaged_settings() {
        let dir = crate::selection_tests::TestHome::new();
        let path = dir.0.join(diagnostics_settings::SETTINGS_FILE);
        let marker = Sharing::stop_file(&path);
        fs::write(&marker, []).unwrap();
        let mut state = Diagnostics::new(&dir.0, &dir.0, None);
        state.start_default("one").unwrap();
        assert!(!path.exists());
        assert!(marker.is_file());
        fs::remove_file(marker).unwrap();
        for choice in [
            json!(false), json!(true), json!(null), json!({}), json!({"enabled":false}),
            json!({"enabled":true,"notice":"old","epoch":42}),
            json!({"default_on":true,"notice":"old","epoch":13}),
            json!({"default_on":true,"notice":"one","epoch":0}),
        ] {
            let doc = json!({(QUALITY_KEY):choice});
            crate::atomic(&path, &doc).unwrap();
            let mut state = Diagnostics::new(&dir.0, &dir.0, None);
            state.start_default("one").unwrap();
            assert!(!matches!(state.sharing(), Sharing::Enabled(_)));
            assert_eq!(Settings::document(&path).unwrap(), doc);
        }
        let legacy = json!({"QUALITY_SHARING":{"enabled":false}});
        crate::atomic(&path, &legacy).unwrap();
        let mut legacy_state = Diagnostics::new(&dir.0, &dir.0, None);
        legacy_state.start_default("one").unwrap();
        assert_eq!(Settings::document(&path).unwrap(), legacy);
        fs::remove_file(&path).unwrap();
        let pending = path.with_extension("pending");
        fs::create_dir(&pending).unwrap();
        let mut state = Diagnostics::new(&dir.0, &dir.0, None);
        assert!(state.start_default("one").is_err());
        assert_eq!(state.sharing(), Sharing::Inactive);
        assert!(!path.exists());
        fs::remove_dir(pending).unwrap();
    }

    #[test]
    fn damaged_settings_survive_edits_and_never_prevent_withdrawal() {
        let dir = crate::selection_tests::TestHome::new();
        let path = dir.0.join(diagnostics_settings::SETTINGS_FILE);
        let marker = Sharing::stop_file(&path);
        for bytes in [br#"{"partial":1"#.as_slice(), b"[{}]", b"null", &[0xff, 0xfe]] {
            fs::write(&path, bytes).unwrap();
            let mut state = Diagnostics::new(&dir.0, &dir.0, None);
            assert!(!state.enabled());
            assert!(state.start_default("one").is_err());
            assert_eq!(state.sharing(), Sharing::Inactive);
            assert!(state.update(&json!({(DETAILS_KEY):false})).is_some());
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert!(state.update(&json!({(QUALITY_KEY):false})).is_some());
            assert_eq!(state.sharing(), Sharing::Declined);
            assert!(marker.is_file());
            assert_eq!(fs::read(&path).unwrap(), bytes);
            fs::remove_file(&marker).unwrap();
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn withdrawal_survives_failed_replace_and_later_unrelated_edits() {
        let dir = std::env::temp_dir().join(format!("honghud-revoke-{}-{}",
            std::process::id(), diagnostics_settings::unix_ms()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join(diagnostics_settings::SETTINGS_FILE);
        let pending = path.with_extension("pending");
        let grant = json!({(QUALITY_KEY):{"enabled":true,"notice":"first","epoch":42}});
        fs::write(&path, grant.to_string()).unwrap();
        fs::create_dir(&pending).unwrap(); // Block only the atomic settings replace.
        let saved = || {
            let doc = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            Sharing::read(&doc, Some("first"))
        };
        let mut state = Diagnostics::new(&dir, &dir, None);
        state.settings.sharing = saved();
        assert_eq!(state.sharing(), Sharing::Enabled(42));
        assert!(state.update(&json!({(QUALITY_KEY):false})).is_some());
        assert_eq!(state.panel_state(None)["qualityChoice"], false);
        assert_eq!(saved(), Sharing::Enabled(42)); // Restart still sees the old file.
        assert_eq!(saved().respect_stop(&path), Sharing::Declined);
        fs::remove_dir(pending).unwrap();
        assert!(state.update(&json!({(DETAILS_KEY):false})).is_none());
        assert_eq!(saved(), Sharing::Declined);
        assert_eq!(state.sharing(), Sharing::Declined);
        assert!(state.update(&json!({(QUALITY_KEY):true})).is_some()); // No receiver.
        assert_eq!(saved().respect_stop(&path), Sharing::Declined);
        drop(state);
        assert_eq!(Diagnostics::new(&dir, &dir, None).sharing(), Sharing::Declined);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn withdrawal_without_any_writable_directory_stops_this_run() {
        let dir = std::env::temp_dir().join(format!("honghud-no-dir-{}-{}",
            std::process::id(), diagnostics_settings::unix_ms()));
        assert!(!dir.exists());
        let mut state = Diagnostics::new(&dir, &dir, None);
        state.settings.sharing = Sharing::Enabled(42);
        let error = state.update(&json!({(QUALITY_KEY):false})).unwrap();
        assert!(error.contains("未能保存"));
        assert_eq!(state.sharing(), Sharing::Declined);
        assert!(!dir.exists());
        assert_eq!(state.panel_state(None)["qualityStopUnsaved"], true);
        fs::create_dir(&dir).unwrap();
        assert!(state.update(&json!({(QUALITY_KEY):false})).is_none());
        assert_eq!(state.panel_state(None)["qualityStopUnsaved"], false);
        assert_eq!(state.sharing(), Sharing::Declined);
        assert_eq!(Diagnostics::new(&dir, &dir, None).sharing(), Sharing::Declined);
        fs::remove_file(&state.settings_path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn default_events_flush_together_and_opt_out_stays_off() {
        let dir = std::env::temp_dir().join(format!("honghud-logging-{}-{}",
            std::process::id(), diagnostics_settings::unix_ms()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("diagnostics.jsonl");
        {
            let mut state = Diagnostics::new(&dir, &dir, None);
            assert_eq!(state.panel_state(None)["enabled"], true);
            assert_eq!(state.panel_state(None)["maxMb"], 5);
            assert!(state.panel_state(None)["qualityChoice"].is_null());
            assert!(state.update(&json!({"quality_sharing":true})).is_some());
            assert!(state.update(&json!({"quality_sharing":false})).is_none());
            assert_eq!(state.panel_state(None)["qualityChoice"], false);
            assert!(state.enabled());
            state.record(Level::Info, "desktop_start", "started");
            state.record(Level::Error, "failure", "no connection");
            for _ in 0..100 {
                state.record(Level::Error, "failure", "no connection");
            }
            assert!(!path.exists());
            state.flush().unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 2);
            assert!(state.update(&json!({(ENABLED_KEY):false})).is_none());
        }
        let saved = fs::read(&path).unwrap();
        let mut state = Diagnostics::new(&dir, &dir, None);
        state.record(Level::Error, "failure", "not written");
        state.flush().unwrap();
        assert_eq!(saved, fs::read(&path).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_persist_independently_and_reject_invalid_limits() {
        let home = std::env::temp_dir().join(format!(
            "honghud-desktop-diagnostics-{}-{}",
            std::process::id(),
            diagnostics_settings::unix_ms()
        ));
        fs::create_dir(&home).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(home.clone());
        let settings = home.join(diagnostics_settings::SETTINGS_FILE);
        let override_path = home.join("custom.jsonl");
        let mut state = Diagnostics::new(&home, &home, Some(&override_path));
        assert_eq!(state.panel_state(None)["enabled"], true);
        assert_eq!(state.panel_state(None)["maxMb"], 5);
        assert_eq!(state.update(&json!({(MAX_MB_KEY): 2})), None);
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&settings).unwrap()).unwrap(),
            json!({(MAX_MB_KEY): 2})
        );
        assert_eq!(state.update(&json!({(ENABLED_KEY): false})), None);
        for bad in [
            json!(0),
            json!(3),
            json!(11),
            json!(-1),
            json!(1.5),
            json!("2"),
            json!(u64::MAX),
        ] {
            assert!(state.update(&json!({(MAX_MB_KEY): bad})).is_some());
        }
        assert_eq!(state.panel_state(None)["alwaysShowDetails"], true);
        assert_eq!(state.update(&json!({(DETAILS_KEY): false})), None);
        for key in [8, 9, 10, 12, 99] {
            assert!(state.update(&json!({"snapshot_hotkey":key})).is_some());
        }
        assert_eq!(state.update(&json!({"snapshot_hotkey":5,"boss_gameplay_only":true})), None);
        assert_eq!(state.panel_state(None)["snapshotKey"], 5);
        assert_eq!(state.panel_state(None)["bossGameplayOnly"], true);
        assert!(state.update(&json!({(DETAILS_KEY): "false"})).is_some());
        assert_eq!(state.panel_state(None)["hellwyrmMinimap"], true);
        assert_eq!(state.panel_state(None)["hellwyrmWorld"], true);
        assert_eq!(state.update(&json!({"hellwyrm_world":false})), None);
        assert_eq!(state.update(&json!({"hellwyrm_minimap":false})), None);
        assert_eq!(state.update(&json!({"hellwyrm_world":true})), None);
        assert!(state.update(&json!({"hellwyrm_minimap":true,"hellwyrm_world":1})).is_some());
        let reopened = Diagnostics::new(&home, &home, Some(&override_path));
        assert_eq!(reopened.panel_state(None)["hellwyrmMinimap"], false);
        assert_eq!(reopened.panel_state(None)["hellwyrmWorld"], true);
        assert_eq!(reopened.panel_state(None)["alwaysShowDetails"], false);
        assert_eq!(reopened.panel_state(None)["enabled"], false);
        assert_eq!(reopened.panel_state(None)["maxMb"], 2);
        let output = fs::read_to_string(override_path).unwrap();
        let events: Vec<Value> = output
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["max_mb"], 2);
        assert_eq!(events[1]["enabled"], false);
        assert_eq!(events[1]["kind"], "log");
        fs::write(
            &settings,
            r#"{"diagnostics_max_mb":999,"perf_telemetry":true}"#,
        )
        .unwrap();
        let reloaded = Diagnostics::new(&home, &home, None);
        assert_eq!(reloaded.panel_state(None)["maxMb"], 5);
        assert_eq!(reloaded.panel_state(None)["enabled"], true);
    }
}
