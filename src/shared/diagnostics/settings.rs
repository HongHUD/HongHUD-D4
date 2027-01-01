use serde_json::Value;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SNAPSHOT_KEY: &str = "snapshot_hotkey";
pub const BOSS_PLAY_KEY: &str = "boss_gameplay_only";
pub const SNAPSHOTS: &str = "scene-reports";

// F8–F10 belong to the overlay. Windows reserves F12 for the debugger.
pub fn snapshot_key(value: &Value) -> Option<u8> {
    match value.as_u64()? {
        key @ (0..=7 | 11) => Some(key as u8),
        _ => None,
    }
}

pub const SETTINGS_FILE: &str = "settings.json";
pub const DETAILS_KEY: &str = "always_show_affix_details";
pub const MINI_KEY: &str = "hellwyrm_minimap";
pub const WORLD_KEY: &str = "hellwyrm_world";
pub const ENABLED_KEY: &str = "perf_telemetry";
pub const MAX_MB_KEY: &str = "diagnostics_max_mb";
pub const DEFAULT_MAX_MB: usize = 5;

// This is a public release notice, never a user-provided URL or a secret.
// A changed recipient, jurisdiction or policy stops the previous configuration.
pub const QUALITY_NOTICE: Option<&str> = if cfg!(any(test, debug_assertions)) {
    None
} else {
    match option_env!("HONGHUD_QUALITY_NOTICE") {
        Some(text) if !text.is_empty() => Some(text),
        _ => None,
    }
};
pub const QUALITY_KEY: &str = "quality_sharing";

// A developer shell can inherit a production notice. Gate sampling in the
// overlay as well as sending in the desktop, even for optimized dev builds.
pub fn stable_release(version: &str) -> bool {
    let Some(version) = version.strip_prefix('v') else { return false };
    version.split('.').count() == 3
        && version.split('.').all(|s| s.parse::<u16>().is_ok_and(|n| n.to_string() == s))
}

fn configured_notice() -> Option<&'static str> {
    QUALITY_NOTICE.filter(|_| option_env!("HONGHUD_VERSION").is_some_and(stable_release))
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Sharing {
    #[default]
    Inactive,
    Declined,
    // Local-only epoch. Never included in the report.
    Enabled(u64),
}

impl Sharing {
    // A failed settings write can leave stale values on disk. Only the user
    // switching statistics back on may remove this marker.
    pub fn stop_file(path: &Path) -> PathBuf {
        path.with_extension("quality-off")
    }

    pub fn blocked(path: &Path) -> bool {
        !matches!(fs::symlink_metadata(Self::stop_file(path)), Err(e) if e.kind() == io::ErrorKind::NotFound)
    }

    pub fn respect_stop(self, path: &Path) -> Self {
        if Self::blocked(path) { Self::Declined } else { self }
    }

    pub fn read(document: &Value, notice: Option<&str>) -> Self {
        let saved = &document[QUALITY_KEY];
        if saved == false || saved["enabled"] == false {
            return Self::Declined;
        }
        // A default must not look like a user's affirmative choice to older
        // versions. Both modes are tied to the exact embedded notice.
        let enabled = matches!(
            (saved.get("enabled"), saved.get("default_on")),
            (Some(Value::Bool(true)), None) | (None, Some(Value::Bool(true)))
        );
        if enabled && notice.is_some() && saved["notice"].as_str() == notice {
            return saved["epoch"].as_u64().filter(|&n| n > 0)
                .map(Self::Enabled).unwrap_or_default();
        }
        Self::Inactive
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HellwyrmSettings {
    pub minimap: bool,
    pub world: bool,
}

impl Default for HellwyrmSettings {
    fn default() -> Self {
        Self { minimap: true, world: true }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub snapshot_key: u8,
    pub boss_gameplay_only: bool,
    pub always_show_details: bool,
    pub hellwyrm: HellwyrmSettings,
    pub preference: Option<bool>,
    pub sharing: Sharing,
    pub max_mb: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            snapshot_key: 7,
            boss_gameplay_only: false,
            always_show_details: true,
            hellwyrm: HellwyrmSettings::default(),
            preference: None,
            sharing: Sharing::Inactive,
            max_mb: DEFAULT_MAX_MB,
        }
    }
}

impl Settings {
    pub fn from_document(document: &Value) -> Self {
        Self {
            snapshot_key: snapshot_key(&document[SNAPSHOT_KEY]).unwrap_or(7),
            boss_gameplay_only: document[BOSS_PLAY_KEY].as_bool().unwrap_or(false),
            always_show_details: document[DETAILS_KEY].as_bool().unwrap_or(true),
            hellwyrm: HellwyrmSettings {
                minimap: document[MINI_KEY].as_bool().unwrap_or(true),
                world: document[WORLD_KEY].as_bool().unwrap_or(true),
            },
            preference: document[ENABLED_KEY].as_bool(),
            sharing: Sharing::read(document, configured_notice()),
            max_mb: valid_max_mb(&document[MAX_MB_KEY]).unwrap_or(DEFAULT_MAX_MB),
        }
    }

    /// Only a missing file is a new profile. A malformed file must remain
    /// available for recovery even when the panel saves one unrelated toggle.
    pub fn document(path: &Path) -> io::Result<Value> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData,
                    "settings.json 格式异常，已保留原文件。请先备份并修复设置文件。")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Value::Object(Default::default())),
            Err(error) => Err(error),
        }
    }

    pub fn read(path: &Path) -> io::Result<Self> {
        let mut settings = Self::from_document(&Self::document(path)?);
        if configured_notice().is_some() {
            settings.sharing = settings.sharing.respect_stop(path);
        }
        Ok(settings)
    }

    pub fn enabled(self) -> bool {
        self.preference.unwrap_or(true)
    }

    pub fn max_bytes(self) -> usize {
        self.max_mb * 1024 * 1024
    }
}

pub fn valid_max_mb(value: &Value) -> Option<usize> {
    match value.as_u64()? {
        mb @ (1 | 2 | 5 | 10) => Some(mb as usize),
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn equipment_details_default_on_and_respect_an_explicit_opt_out() {
    use serde_json::json;
    assert!(Settings::default().always_show_details);
    assert!(Settings::from_document(&json!({"perf_telemetry": false})).always_show_details);
    for value in [false, true] {
        let saved = json!({(DETAILS_KEY): value});
        assert_eq!(Settings::from_document(&saved).always_show_details, value);
    }
}

pub fn environment_path() -> Option<PathBuf> {
    std::env::var_os("D4_PERF_LOG")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub fn log_path(home: &Path, override_path: Option<&Path>) -> PathBuf {
    override_path
        .map(Path::to_owned)
        .unwrap_or_else(|| home.join("diagnostics.jsonl"))
}

pub fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
