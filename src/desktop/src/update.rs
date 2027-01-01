use super::Action;
use std::os::windows::process::CommandExt;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tao::event_loop::EventLoopProxy;

mod transaction;
use transaction::local;
pub use transaction::StartupGate;

#[cfg(test)]
mod tests;

pub const VERSION: &str = match option_env!("HONGHUD_VERSION") {
    Some(version) => version,
    None => concat!("v", env!("CARGO_PKG_VERSION")),
};
const STORE: &str = ".honghud-updates";
// The release verifier reads this same file. Pass it to the worker even for a custom build.
const OFFICIAL_BASE: &str = include_str!("update/official-base.txt").trim_ascii();
const BASE: &str = match option_env!("HONGHUD_UPDATE_BASE") {
    Some(s) => s,
    None => OFFICIAL_BASE,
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
pub fn forward(root: &Path) -> super::Result<bool> {
    if installation(root) != root {
        return Ok(false);
    }
    let store = root.join(STORE);
    let Some(name) = transaction::active(&store)? else {
        return Ok(false);
    };
    let next = store.join(name);
    let exe = next.join("HongHUD-D4.exe");
    if !local(&next)? || !local(&exe)? {
        return Err("当前程序文件缺失，请保留原目录和备份，重新解压到空目录。".into());
    }
    Command::new(exe)
        .current_dir(next)
        .args(std::env::args_os().skip(1))
        .spawn()?;
    Ok(true)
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
    let path = verified_cache(root, home)?;
    let flag = path.join("pinned");
    local(&flag)?;
    local(&flag.with_extension("pending"))?;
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
    local(&file).ok()?;
    let row: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let digest = |field: &str| {
        row[field].as_str().is_some_and(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
        })
    };
    let previous = row["previous"].as_str()?;
    let version = row["version"].as_str()?;
    if row["schema"] != 1
        || row["id"] != id
        || row["current"] != VERSION
        || !stable(version)
        || !digest("installed")
        || !digest("program")
        || !digest("data")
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
    if !local(&path).ok()?
        || !local(&path.join("bin")).ok()?
        || [
            "HongHUD-D4.exe",
            "bin/HongHUD-Overlay.exe",
            "WebView2Loader.dll",
        ]
        .iter()
        .any(|name| !path.join(name).is_file() || !local(&path.join(name)).unwrap_or(false))
    {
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
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// The worker has staged a candidate and still holds the switch gate.
/// A dismissal must not turn into approval if the player closes manually.
pub struct RestartTicket(PathBuf);

impl RestartTicket {
    pub fn open(root: &Path, id: &str) -> super::Result<Self> {
        if !valid_id(id) {
            return Err("invalid switch id".into());
        }
        let store = installation(root).join(STORE);
        let next = store.join(id);
        let pending = store.join(format!("{id}.pending"));
        if !local(&store)?
            || !local(&next)?
            || !local(&pending)?
            || fs::read_to_string(pending)? != id
            || transaction::active(&store)?.as_deref() == Some(id)
            || ["approved", "ready", "cancelled"]
                .iter()
                .any(|f| local(&next.join(f)).unwrap_or(true))
        {
            return Err("incorrect switch ticket".into());
        }
        Ok(Self(next))
    }

    pub fn approve(&self) -> std::io::Result<()> {
        fs::File::create_new(self.0.join("approved")).map(drop)
    }

    pub fn cancel(self) {
        let _ = fs::File::create_new(self.0.join("cancelled"));
    }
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
        "startup" | "backup" | "recovery" | "write" | "interrupted" | "busy" => code,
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

fn verified_cache(root: &Path, home: &Path) -> std::io::Result<PathBuf> {
    let path = cache(root, home);
    for dir in [home.join("updates"), path.clone()] {
        if !local(&dir)? {
            fs::create_dir(&dir)?;
        }
    }
    Ok(path)
}

fn script_command(root: &Path, home: &Path, mode: &str, expected: &str) -> super::Result<Command> {
    let cache = verified_cache(root, home)?;
    let modules = cache.join("update");
    if !local(&modules)? {
        fs::create_dir(&modules)?;
    }
    for (name, bytes) in [
        ("update.ps1", include_bytes!("update.ps1").as_slice()),
        (
            "update/profile.ps1",
            include_bytes!("update/profile.ps1").as_slice(),
        ),
        (
            "update/recovery.ps1",
            include_bytes!("update/recovery.ps1").as_slice(),
        ),
        (
            "update/transition.ps1",
            include_bytes!("update/transition.ps1").as_slice(),
        ),
        (
            "update/transfer.ps1",
            include_bytes!("update/transfer.ps1").as_slice(),
        ),
    ] {
        let path = cache.join(name);
        local(&path)?;
        // Replace rather than truncate an existing file or hard link.
        let temp = cache.join(format!("{}.tmp", windows::core::GUID::new()?.to_u128()));
        {
            use std::io::Write;
            let mut out = fs::File::create_new(&temp)?;
            out.write_all(bytes)?;
        }
        fs::rename(temp, path)?;
    }
    let ps = PathBuf::from(std::env::var_os("SystemRoot").ok_or("缺少 Windows 目录")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut cmd = Command::new(ps);
    cmd.creation_flags(0x08000000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(cache.join("update.ps1"))
        .env("HUD_MODE", mode)
        .env("HUD_EXPECTED", expected)
        .env("HUD_BASE", BASE)
        .env("HUD_OFFICIAL_BASE", OFFICIAL_BASE)
        .env("HUD_KEY", KEY)
        .env("HUD_VERSION", VERSION)
        .env("HUD_ROOT", installation(root))
        .env("HUD_CURRENT", root)
        .env("HUD_HOME", home)
        .env("HUD_CACHE", cache)
        .env("HUD_PARENT", std::process::id().to_string())
        .env_remove("HONGHUD_TRIAL_ID")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(cmd)
}

pub fn start(root: PathBuf, home: PathBuf, request: Request, proxy: EventLoopProxy<Action>) {
    let (mode, expected) = match request {
        Request::Check {} => ("check", String::new()),
        Request::Install { version } => ("install", version),
        Request::Rollback { version, data } => (if data { "restore" } else { "rollback" }, version),
        Request::Pin { .. } => return,
    };
    std::thread::spawn(move || {
        let offline = matches!(mode, "rollback" | "restore");
        let result = (|| -> super::Result<()> {
            let ticket = if mode == "check" {
                String::new()
            } else {
                format!("{:032x}", windows::core::GUID::new()?.to_u128())
            };
            let mut child = script_command(&root, &home, mode, &expected)?
                .env("HUD_STAGE_ID", &ticket)
                .stdout(Stdio::piped())
                .spawn()?;
            let mut terminal = false;
            for line in BufReader::new(child.stdout.take().unwrap()).lines() {
                let mut status: serde_json::Value = serde_json::from_str(&line?)?;
                let state = status["state"].as_str().ok_or("bad status")?;
                if state == "restart" && (ticket.is_empty() || status["message"] != ticket) {
                    return Err("unexpected switch ticket".into());
                }
                terminal = matches!(state, "current" | "available" | "restart" | "error");
                if !terminal && state != "progress" {
                    return Err("bad status".into());
                }
                if offline {
                    status["offline"] = serde_json::Value::Bool(true);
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
                serde_json::json!({"state":"error","stage":"launcher","code":"launcher","offline":offline}),
            ));
        }
    });
}
