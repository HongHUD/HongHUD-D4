//! All portable installations for one Windows user share the same guide files.
//! Allow only the approved candidate through the short hand-off between processes.
use super::{activating, installation, script_command, valid_id, STORE};
use crate::Result;
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub(super) fn local(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "版本目录或文件不能是链接",
        )),
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) fn active(store: &Path) -> Result<Option<String>> {
    let file = store.join("active");
    if !local(store)? || !local(&file)? {
        return Ok(None);
    }
    let id = fs::read_to_string(file)?;
    if !valid_id(&id) {
        return Err("当前版本记录损坏。请保留原目录和备份，重新解压到空目录。".into());
    }
    Ok(Some(id))
}

pub struct StartupGate(Option<File>);

impl StartupGate {
    pub fn acquire(root: &Path, home: &Path) -> Result<Self> {
        let file = home.join("version-switch.lock");
        local(&file)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(&file);
        let trial = std::env::var("HONGHUD_TRIAL_ID").ok();
        Self::from_lock(lock, root, home, trial.as_deref())
    }

    fn from_lock(
        lock: io::Result<File>,
        root: &Path,
        home: &Path,
        trial: Option<&str>,
    ) -> Result<Self> {
        match lock {
            Ok(file) => Ok(Self(Some(file))),
            Err(e) if e.raw_os_error() == Some(32) => {
                if let Some(id) = trial.filter(|&id| {
                    valid_id(id)
                        && root.file_name().and_then(|s| s.to_str()) == Some(id)
                        && activating(root)
                }) {
                    let pending = fs::read_to_string(home.join("version-switch.pending"))?;
                    if pending
                        .split_once(' ')
                        .is_some_and(|(owner, _)| owner == id)
                    {
                        return Ok(Self(None));
                    }
                }
                Err("助手正在切换版本，请等它重新启动后再试。".into())
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Called under desktop.lock and before opening any profile data. On a
    /// crash Windows drops both locks, but keeps the pre-switch checkpoint.
    pub fn prepare(self, root: &Path, home: &Path) -> Result<Option<Activation>> {
        let journal = home.join("version-switch.pending");
        if self.0.is_some() && local(&journal)? {
            let repaired = script_command(root, home, "repair", "")
                .and_then(|mut cmd| Ok(cmd.status()?.success()))
                .unwrap_or(false);
            if !repaired || journal.try_exists()? {
                return Err("上次切换未完成，未打开可能不完整的数据。请从原安装目录启动，保留 updates 中的备份并检查磁盘和权限。".into());
            }
        }
        if installation(root) == root {
            // The first activation can commit between forward() and acquiring
            // the profile locks. Never reopen the base with the newer data.
            if active(&root.join(STORE))?.is_some() {
                return Err("助手版本刚刚切换，请从原安装目录重新启动。".into());
            }
            return Ok(None);
        }
        let store = installation(root).join(STORE);
        let id = root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if active(&store)?.as_deref() == Some(id) {
            return Ok(None);
        }
        // Older updaters also use approved/pending/ready, without a journal.
        if !activating(root) {
            return Err("请从原安装目录的 Start-HongHUD.bat 启动当前版本。".into());
        }
        Ok(Some(Activation {
            root: root.to_owned(),
            store,
            id: id.to_owned(),
        }))
    }
}

pub struct Activation {
    root: PathBuf,
    store: PathBuf,
    id: String,
}

impl Activation {
    /// The existing updater polls every 200 ms. Finish the handshake before
    /// dispatching any further user action, even if that updater died.
    pub fn acknowledge(self) -> bool {
        if File::create_new(self.root.join("ready")).is_err() {
            return false;
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if active(&self.store).ok().flatten().as_deref() == Some(&self.id) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection_tests::TestHome;

    #[test]
    fn the_profile_gate_only_admits_the_current_approved_candidate() {
        let test = TestHome::new();
        let home = test.0.join("profile");
        let root = test.0.join("portable");
        let store = root.join(STORE);
        let id = "d".repeat(32);
        let app = store.join(&id);
        let pending = store.join(format!("{id}.pending"));
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(&pending, &id).unwrap();
        fs::write(app.join("approved"), []).unwrap();
        let journal = home.join("version-switch.pending");
        let guard = StartupGate::acquire(&root, &home).unwrap();
        assert!(StartupGate::acquire(&test.0.join("another"), &home).is_err());
        let attempt = |value: &str| {
            let result = OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(home.join("version-switch.lock"));
            assert_eq!(result.as_ref().unwrap_err().raw_os_error(), Some(32));
            StartupGate::from_lock(result, &app, &home, Some(value))
        };
        fs::write(&journal, format!("{} {}", "a".repeat(32), "B".repeat(64))).unwrap();
        assert!(attempt(&id).is_err());
        fs::write(&journal, format!("{id} {}", "C".repeat(64))).unwrap();
        assert!(attempt(&"a".repeat(32)).is_err());
        let handoff = attempt(&id).unwrap().prepare(&app, &home).unwrap().unwrap();
        let output = app.join("ready");
        let destination = store.join("active");
        let updater = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !output.is_file() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(output.is_file());
            fs::rename(pending, destination).unwrap();
        });
        assert!(handoff.acknowledge());
        updater.join().unwrap();
        assert!(attempt(&id).is_err());
        drop(guard);
        fs::remove_file(journal).unwrap();
        assert!(StartupGate::acquire(&root, &home)
            .unwrap()
            .prepare(&root, &home)
            .is_err());
        assert!(StartupGate::acquire(&app, &home)
            .unwrap()
            .prepare(&app, &home)
            .unwrap()
            .is_none());
        for dir in [home, root] {
            assert_eq!(dir.parent(), Some(test.0.as_path()));
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn legacy_installer_may_activate_without_creating_a_fictitious_rollback() {
        let test = TestHome::new();
        let root = test.0.join("portable");
        let store = root.join(STORE);
        let id = "e".repeat(32);
        let app = store.join(&id);
        fs::create_dir_all(&app).unwrap();
        fs::write(store.join(format!("{id}.pending")), &id).unwrap();
        let enter = || {
            StartupGate::acquire(&app, &test.0)
                .unwrap()
                .prepare(&app, &test.0)
        };
        assert!(enter().is_err());
        fs::write(app.join("approved"), []).unwrap();
        assert!(enter().unwrap().is_some());
        assert!(crate::update::preferences(&app, &test.0)["previous"].is_null());
        fs::write(app.join("ready"), []).unwrap();
        assert!(enter().is_err());
        fs::rename(store.join(format!("{id}.pending")), store.join("active")).unwrap();
        assert!(enter().unwrap().is_none());
        assert!(crate::update::preferences(&app, &test.0)["previous"].is_null());
        fs::remove_file(test.0.join("version-switch.lock")).unwrap();
        assert_eq!(root.parent(), Some(test.0.as_path()));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_pointer_or_unresolved_transaction_does_not_open_a_profile() {
        let test = TestHome::new();
        let home = test.0.join("profile");
        let root = test.0.join("portable");
        let store = root.join(STORE);
        fs::create_dir_all(&store).unwrap();
        fs::create_dir_all(&home).unwrap();
        let pointer = store.join("active");
        fs::write(&pointer, "../other").unwrap();
        assert!(crate::update::forward(&root).is_err());
        fs::write(&pointer, "a".repeat(32)).unwrap();
        assert!(crate::update::forward(&root).is_err());
        fs::remove_file(pointer).unwrap();
        let journal = home.join("version-switch.pending");
        fs::write(&journal, "unreadable").unwrap();
        fs::write(home.join("last.json"), "original").unwrap();
        let gate = StartupGate::acquire(&root, &home).unwrap();
        let _lock = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(home.join("desktop.lock"))
            .unwrap();
        assert!(gate.prepare(&root, &home).is_err());
        assert_eq!(fs::read_to_string(journal).unwrap(), "unreadable");
        assert_eq!(
            fs::read_to_string(home.join("last.json")).unwrap(),
            "original"
        );
        drop(_lock);
        for dir in [home, root] {
            assert_eq!(dir.parent(), Some(test.0.as_path()));
            fs::remove_dir_all(dir).unwrap();
        }
    }
}
