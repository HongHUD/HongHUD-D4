use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const SETTINGS_FILE: &str = "settings.json";
pub const PREFERENCE_KEY: &str = "perf_telemetry";

pub fn read_preference(path: &Path) -> io::Result<Option<bool>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let settings: serde_json::Value = serde_json::from_slice(&bytes)?;
    Ok(settings[PREFERENCE_KEY].as_bool())
}

pub fn environment_path() -> Option<PathBuf> {
    std::env::var_os("D4_PERF_LOG")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub fn log_path(home: &Path, override_path: Option<&Path>) -> PathBuf {
    override_path
        .map(Path::to_owned)
        .unwrap_or_else(|| home.join("perf.jsonl"))
}

pub fn enabled(preference: Option<bool>, has_override: bool) -> bool {
    preference.unwrap_or(has_override)
}
