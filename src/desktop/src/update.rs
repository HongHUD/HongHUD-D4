use super::Action;
use std::os::windows::process::CommandExt;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tao::event_loop::EventLoopProxy;

#[cfg(test)]
mod tests;

pub const VERSION: &str = match option_env!("HONGHUD_VERSION") {
    Some(version) => version,
    None => concat!("v", env!("CARGO_PKG_VERSION")),
};
const STORE: &str = ".honghud-updates";
const BASE: &str = match option_env!("HONGHUD_UPDATE_BASE") {
    Some(s) => s,
    None => "https://brotherhong.com/updates",
};
const KEY: &str = match option_env!("HONGHUD_UPDATE_PUBLIC_KEY") {
    Some(s) => s,
    None => "",
};
pub fn configured() -> bool {
    !BASE.is_empty() && !KEY.is_empty() && stable(VERSION)
}
pub fn installation(root: &Path) -> &Path {
    root.parent()
        .filter(|p| p.ends_with(STORE))
        .and_then(Path::parent)
        .unwrap_or(root)
}
pub fn forward(root: &Path) -> bool {
    if installation(root) != root {
        return false;
    }
    let store = root.join(STORE);
    let Ok(name) = fs::read_to_string(store.join("active")) else {
        return false;
    };
    if !valid_id(&name) {
        return false;
    }
    let next = store.join(name);
    Command::new(next.join("HongHUD-D4.exe"))
        .current_dir(next)
        .args(std::env::args_os().skip(1))
        .spawn()
        .is_ok()
}

#[derive(Debug, serde::Deserialize)]
#[serde(tag = "update", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Check {},
    Pin { fixed: bool },
    Install { version: String },
    Rollback { version: String, data: bool },
}

// Different portable installations can share a guide library but must not
// borrow each other's version choice or recovery checkpoints.
fn cache(root: &Path, home: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    let path = installation(root)
        .as_os_str()
        .to_string_lossy()
        .to_lowercase();
    let id = Sha256::digest(path.as_bytes());
    let key: String = id.iter().map(|b| format!("{b:02x}")).collect();
    home.join("updates").join(key)
}

pub fn pinned(root: &Path, home: &Path) -> bool {
    cache(root, home)
        .join("pinned")
        .try_exists()
        .unwrap_or(true)
}

pub fn pin(root: &Path, home: &Path, fixed: bool) -> std::io::Result<()> {
    let path = cache(root, home);
    fs::create_dir_all(&path)?;
    let flag = path.join("pinned");
    if fixed {
        crate::atomic_bytes(&flag, b"1")
    } else {
        match fs::remove_file(flag) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

fn stable(version: &str) -> bool {
    let Some(number) = version.strip_prefix('v') else {
        return false;
    };
    number.split('.').count() == 3
        && number
            .split('.')
            .all(|s| s.parse::<u16>().is_ok_and(|n| n.to_string() == s))
}

fn previous(root: &Path, home: &Path) -> Option<serde_json::Value> {
    use serde_json::{json, Value};
    let id = root.file_name()?.to_str()?;
    let store = installation(root).join(STORE);
    if installation(root) == root || !valid_id(id) {
        return None;
    }
    // The new panel becomes ready before the updater can commit "active".
    // During that one launch only, its own approved pending id is authoritative.
    if fs::read_to_string(store.join("active")).ok().as_deref() != Some(id) && !activating(root) {
        return None;
    }
    let file = root.join("recovery.json");
    if fs::metadata(&file).ok()?.len() > 4096 {
        return None;
    }
    let row: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let previous = row["previous"].as_str()?;
    let version = row["version"].as_str()?;
    if row["schema"] != 1
        || row["id"] != id
        || row["current"] != VERSION
        || !stable(version)
        || previous == id
        || (previous != "base" && !valid_id(previous))
    {
        return None;
    }
    let path = if previous == "base" {
        installation(root).to_owned()
    } else {
        store.join(previous)
    };
    if !path.join("HongHUD-D4.exe").is_file() || !path.join("bin/HongHUD-Overlay.exe").is_file() {
        return None;
    }
    let backup = cache(root, home).join("backups").join(format!("{id}.zip"));
    let bytes = backup
        .metadata()
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len());
    Some(json!({"version":version, "backupBytes":bytes, "undo":row["undo"] == true}))
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn activating(root: &Path) -> bool {
    let Some(id) = root.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if !valid_id(id)
        || installation(root) == root
        || !root.join("approved").is_file()
        || root.join("ready").exists()
    {
        return false;
    }
    let pending = installation(root).join(STORE).join(format!("{id}.pending"));
    fs::read_to_string(pending).ok().as_deref() == Some(id)
}

pub fn preferences(root: &Path, home: &Path) -> serde_json::Value {
    serde_json::json!({
        "state":"preferences", "version":VERSION, "fixed":pinned(root,home),
        "previous":previous(root,home),
    })
}

// Only fixed codes cross the process boundary on a failed restart.
pub fn last_failure(root: &Path, home: &Path) -> Option<String> {
    let path = cache(root, home).join("failure");
    let code = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(path);
    Some(match code.as_str() {
        "startup" | "backup" | "recovery" | "write" => code,
        _ => "restart".into(),
    })
}

pub fn diagnostic(status: &serde_json::Value) -> String {
    let token = |key: &str| {
        status[key]
            .as_str()
            .filter(|s| s.len() <= 24 && s.bytes().all(|b| b.is_ascii_lowercase()))
            .unwrap_or("unknown")
    };
    format!(
        "stage={} reason={} source={} http={} attempt={} bytes={}/{} wait={}",
        token("stage"),
        token("code"),
        token("source"),
        status["http"].as_u64().unwrap_or(0),
        status["attempt"].as_u64().unwrap_or(0),
        status["received"].as_u64().unwrap_or(0),
        status["total"].as_u64().unwrap_or(0),
        status["wait"].as_u64().unwrap_or(0)
    )
}

pub fn start(root: PathBuf, home: PathBuf, request: Request, proxy: EventLoopProxy<Action>) {
    let (mode, expected) = match request {
        Request::Check {} => ("check", String::new()),
        Request::Install { version } => ("install", version),
        Request::Rollback { version, data } => (if data { "restore" } else { "rollback" }, version),
        Request::Pin { .. } => return,
    };
    std::thread::spawn(move || {
        let result = (|| -> super::Result<()> {
            let cache = cache(&root, &home);
            let modules = cache.join("update");
            fs::create_dir_all(&modules)?;
            let script = cache.join("update.ps1");
            fs::write(&script, include_bytes!("update.ps1"))?;
            fs::write(
                modules.join("profile.ps1"),
                include_bytes!("update/profile.ps1"),
            )?;
            fs::write(
                modules.join("recovery.ps1"),
                include_bytes!("update/recovery.ps1"),
            )?;
            fs::write(
                modules.join("transfer.ps1"),
                include_bytes!("update/transfer.ps1"),
            )?;
            let ps = PathBuf::from(std::env::var_os("SystemRoot").ok_or("缺少 Windows 目录")?)
                .join("System32/WindowsPowerShell/v1.0/powershell.exe");
            let mut child = Command::new(ps)
                .creation_flags(0x08000000)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                ])
                .arg(script)
                .env("HUD_MODE", mode)
                .env("HUD_EXPECTED", expected)
                .env("HUD_BASE", BASE)
                .env("HUD_KEY", KEY)
                .env("HUD_VERSION", VERSION)
                .env("HUD_ROOT", installation(&root))
                .env("HUD_CURRENT", &root)
                .env("HUD_HOME", &home)
                .env("HUD_CACHE", cache)
                .env("HUD_PARENT", std::process::id().to_string())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let mut terminal = false;
            for line in BufReader::new(child.stdout.take().unwrap()).lines() {
                let status: serde_json::Value = serde_json::from_str(&line?)?;
                let state = status["state"].as_str().ok_or("bad status")?;
                terminal = matches!(state, "current" | "available" | "restart" | "error");
                if !terminal && state != "progress" {
                    return Err("bad status".into());
                }
                let _ = proxy.send_event(Action::Update(status));
                if terminal {
                    break;
                }
            }
            let exit = child.wait()?;
            if !terminal || !exit.success() {
                return Err("no result".into());
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = proxy.send_event(Action::Update(
                serde_json::json!({"state":"error","stage":"launcher","code":"launcher"}),
            ));
        }
    });
}
