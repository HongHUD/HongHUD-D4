//! Own the child process and the two atomic desktop ↔ overlay files.
use super::{atomic_bytes, build_cache, session, Result};
use serde_json::Value;
use std::{
    fs, io,
    path::PathBuf,
    process::{Child, Command},
    time::{Duration, Instant},
};

type Snapshot = session::Snapshot<String, Value, String>;

pub(super) struct Engine {
    pub(super) root: PathBuf,
    pub(super) home: PathBuf,
    pub(super) session: PathBuf,
    child: Option<Child>,
    pub(super) revision: u64,
    pub(super) key: u64,
    pub(super) saved_variant: Option<usize>,
    pub(super) cache_error: Option<io::Error>,
    pub(super) start_error: Option<io::Error>,
}
impl Engine {
    pub(super) fn new(root: PathBuf, home: PathBuf, session: PathBuf) -> Self {
        Self {
            root,
            home,
            session,
            child: None,
            revision: 0,
            key: 0,
            saved_variant: None,
            cache_error: None,
            start_error: None,
        }
    }

    pub(super) fn publish(&mut self, b: &Value, i: usize, new: bool) -> Result<()> {
        if i >= b["variants"].as_array().ok_or("配装缺少变体")?.len() {
            return Err("变体不存在".into());
        }
        let revision = self.revision + 1;
        let key = if new { revision } else { self.key };
        let selection = session::Selection {
            revision,
            build_key: key.to_string(),
            build: b,
            variant: i,
            visible: (self.revision == 0).then_some(true),
            affix_style: session::AffixStyle::default(),
        };
        atomic_bytes(
            &self.session.join(session::SELECTION_FILE),
            &serde_json::to_vec(&selection)?,
        )?;
        self.revision = revision;
        self.key = key;
        Ok(())
    }
    pub(super) fn select(&mut self, b: &Value, i: usize, new: bool) -> Result<()> {
        self.publish(b, i, new)?;
        self.remember(b, i);
        // Keep the imported plans browsable and restartable even if the engine is absent.
        self.start_error = self.ensure_running().err();
        Ok(())
    }
    /// Reject old replies before persisting a tray choice or notifying the panel.
    pub(super) fn read_status(&mut self, current: &Value) -> Option<Value> {
        let bytes = fs::read(self.session.join(session::STATUS_FILE)).ok()?;
        let snapshot: Snapshot = serde_json::from_slice(&bytes).ok()?;
        let reply = &snapshot.current;
        if reply.revision != self.revision || reply.bd != current["bd"].as_str()? {
            return None;
        }
        let variant = reply.variant;
        if reply.error.is_none()
            && current["variants"].get(variant).is_some()
            && self.saved_variant != Some(variant)
        {
            self.remember(current, variant);
        }
        serde_json::to_value(snapshot).ok()
    }
    pub(super) fn poll_exit(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
        let exit = self.child.as_mut().map_or(Ok(None), Child::try_wait)?;
        if exit.is_some() {
            self.child = None;
        }
        Ok(exit)
    }

    pub(super) fn running(&self) -> bool {
        self.child.is_some()
    }

    fn ensure_running(&mut self) -> io::Result<()> {
        self.poll_exit()?;
        if self.child.is_none() {
            let stop = self.session.join(session::STOP_FILE);
            if stop.exists() {
                fs::remove_file(stop)?;
            }
            self.child = Some(
                Command::new(self.root.join("bin/HongHUD-Overlay.exe"))
                    .arg("--desktop")
                    .arg(&self.session)
                    .current_dir(&self.root)
                    .spawn()?,
            );
        }
        Ok(())
    }
    pub(super) fn remember(&mut self, build: &Value, variant: usize) {
        // A disk error must not roll the panel back after the overlay has switched.
        self.saved_variant = Some(variant);
        self.cache_error = build_cache::remember(&self.home, build, variant).err();
    }
    pub(super) fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = fs::write(self.session.join(session::STOP_FILE), []);
            let deadline = Instant::now() + Duration::from_millis(800);
            while Instant::now() < deadline {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}
