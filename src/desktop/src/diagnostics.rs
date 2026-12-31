mod worker;

use crate::diagnostics_log::{self, Events, Level};
use crate::diagnostics_settings::{self, Settings, DETAILS_KEY, ENABLED_KEY, MAX_MB_KEY};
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
    log: Option<worker::Writer>,
    events: Events,
}

impl Diagnostics {
    pub fn new(home: &Path, root: &Path, override_path: Option<&Path>) -> Self {
        let settings_path = home.join(diagnostics_settings::SETTINGS_FILE);
        // Relative overrides resolve against the same directory as the overlay's working directory.
        let log_path = root.join(diagnostics_settings::log_path(home, override_path));
        let settings = Settings::read(&settings_path).unwrap_or(Settings {
            preference: Some(false),
            ..Settings::default()
        });
        let log = worker::Writer::start(log_path.clone(), settings_path.clone()).ok();
        Self {
            settings_path,
            log,
            log_path,
            hellwyrm_available: crate::hellwyrm_data::load(home, &root.join("data")).is_ok(),
            settings,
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

    pub fn panel_state(&self, error: Option<String>) -> Value {
        use diagnostics_settings::Sharing;
        let choice = match self.sharing() {
            Sharing::Unanswered => None,
            Sharing::Declined => Some(false),
            Sharing::Accepted(_) => Some(true),
        };
        json!({"snapshotKey": self.settings.snapshot_key, "bossGameplayOnly": self.settings.boss_gameplay_only,
            "qualityNotice":crate::quality::notice(), "qualityChoice":choice,
            "alwaysShowDetails":self.settings.always_show_details, "enabled":self.enabled(), "maxMb":self.settings.max_mb,
            "hellwyrmAvailable":self.hellwyrm_available,
            "hellwyrmMinimap":self.settings.hellwyrm.minimap, "hellwyrmWorld":self.settings.hellwyrm.world,
            "path":self.log_path.to_string_lossy(), "error":error})
    }

    pub fn update(&mut self, command: &Value) -> Option<String> {
        let next = match self.save(command) {
            Ok(next) => next,
            Err(error) => return Some(format!("无法保存设置（{error}）")),
        };
        let old_max = self.settings.max_mb;
        let was_enabled = self.enabled();
        self.settings = next;
        let enabled = self.enabled();
        let changed = old_max != next.max_mb || was_enabled != enabled;
        let max_bytes = next.max_bytes();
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
            .and_then(|writer| writer.change(max_bytes, record))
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
        let mut document = match fs::read(&self.settings_path) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
                .ok()
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({})),
            Err(error) if error.kind() == io::ErrorKind::NotFound => json!({}),
            Err(error) => return Err(error),
        };
        if let Some(value) = command.get(diagnostics_settings::QUALITY_KEY) {
            let accepted = value.as_bool().ok_or(io::ErrorKind::InvalidInput)?;
            document[diagnostics_settings::QUALITY_KEY] = if accepted {
                if crate::quality::notice().is_none() {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "此版本未配置统计接收服务"));
                }
                json!({"enabled":true, "notice":diagnostics_settings::QUALITY_NOTICE,
                    "epoch":diagnostics_settings::unix_ms()})
            } else {
                json!({"enabled":false})
            };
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
        Ok(Settings::from_document(&document))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
