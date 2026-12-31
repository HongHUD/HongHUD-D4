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
// A changed recipient, jurisdiction or policy invalidates a prior grant.
pub const QUALITY_NOTICE: Option<&str> = if cfg!(any(test, debug_assertions)) {
    None
} else {
    match option_env!("HONGHUD_QUALITY_NOTICE") {
        Some(text) if !text.is_empty() => Some(text),
        _ => None,
    }
};
pub const QUALITY_KEY: &str = "quality_sharing";

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Sharing {
    #[default]
    Unanswered,
    Declined,
    // Local-only epoch. Never included in the report.
    Accepted(u64),
}

impl Sharing {
    pub fn read(document: &Value, notice: Option<&str>) -> Self {
        let saved = &document[QUALITY_KEY];
        match saved["enabled"].as_bool() {
            Some(false) => Self::Declined,
            Some(true) if notice.is_some() && saved["notice"].as_str() == notice => {
                saved["epoch"].as_u64().filter(|&n| n > 0)
                    .map(Self::Accepted).unwrap_or_default()
            }
            _ => Self::Unanswered,
        }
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
            sharing: Sharing::Unanswered,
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
            sharing: Sharing::read(document, QUALITY_NOTICE),
            max_mb: valid_max_mb(&document[MAX_MB_KEY]).unwrap_or(DEFAULT_MAX_MB),
        }
    }

    pub fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Ok(Self::from_document(&serde_json::from_slice(&bytes)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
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
