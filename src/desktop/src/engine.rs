//! Own the child process and the two atomic desktop ↔ overlay files.
use super::{atomic_bytes, build_cache, session, Result};
#[cfg(test)]
#[path = "../../shared/session_job.rs"]
mod session_job;
#[cfg(test)]
mod tests;
use serde_json::Value;
use std::{
    fs, io,
    os::windows::io::{FromRawHandle, OwnedHandle},
    path::PathBuf,
    process::{Child, Command},
    time::{Duration, Instant},
};
use windows::{
    core::{GUID, HSTRING},
    Win32::{
        Foundation::{GetLastError, ERROR_ALREADY_EXISTS},
        System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
    },
};

type Snapshot = session::Snapshot<String, String>;
type OwnedQuality = (session::InstanceId, session::Quality);
pub(super) type Startup = std::result::Result<Option<Value>, String>;

pub(super) enum Change {
    Guide(usize),
    Variant(usize),
    Preferences,
}

struct Overlay {
    child: Child,
    // Only the desktop keeps a handle. Windows also closes it on a crash.
    _job: OwnedHandle,
}

pub(super) struct OverlayExit {
    pub status: std::process::ExitStatus,
    pub selected: Option<usize>,
    pub quality: Option<OwnedQuality>,
}

fn create_job(id: session::InstanceId) -> io::Result<OwnedHandle> {
    let name = HSTRING::from(id.job_name());
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // The desktop is the owner, never a member. A second copy of the launch
    // command cannot become another writer of the same session's status.
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
    // SAFETY: the new job handle is owned exactly once and is not inherited.
    // The information class, pointer and byte count refer to the same type.
    unsafe {
        let job = CreateJobObjectW(None, &name)?;
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        let owner = OwnedHandle::from_raw_handle(job.0);
        if exists {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        )?;
        Ok(owner)
    }
}

pub(super) struct Engine {
    pub(super) root: PathBuf,
    pub(super) home: PathBuf,
    pub(super) session: PathBuf,
    overlay: Option<Overlay>,
    instance: Option<session::InstanceId>,
    // Bind each successful publication to the original case-sensitive id
    // and source, including the platform and the source's own revision.
    published_guide: Option<(String, Value)>,
    variant_revision: u64,
    pub(super) revision: u64,
    pub(super) key: u64,
    pub(super) saved_variant: Option<usize>,
    pub(super) cache_error: Option<io::Error>,
    pub(super) start_error: Option<io::Error>,
}
impl Engine {
    /// Only the selection worker crosses the thread boundary. The UI closure
    /// and its result stay on the event-loop thread. Always join before
    /// returning a UI error so Drop can stop a child launched in parallel.
    pub(super) fn restore_during<T>(
        &mut self,
        create_ui: impl FnOnce() -> Result<T>,
    ) -> Result<(T, Startup)> {
        let (ui, restored) = std::thread::scope(|scope| -> Result<_> {
            let worker = std::thread::Builder::new()
                .name("restore-guide".into())
                .spawn_scoped(scope, || self.restore_startup());
            let ui = create_ui()?;
            let restored = match worker {
                Ok(task) => Some(task.join().map_err(|_| "恢复攻略线程异常退出")?),
                Err(_) => None,
            };
            Ok((ui, restored))
        })?;
        Ok((ui, restored.unwrap_or_else(|| self.restore_startup())))
    }

    // Restore exactly once, independently of WebView2's own initialization.
    // The launch and atomic selection still use the same path as a manual
    // selection. Only the UI thread can display the resulting snapshot.
    fn restore_startup(&mut self) -> Startup {
        let Some((build, variant)) = build_cache::startup(&self.home) else {
            return Ok(None);
        };
        self.select(&build, Change::Guide(variant))
            .map_err(|e| e.to_string())?;
        Ok(Some(build))
    }

    pub(super) fn new(root: PathBuf, home: PathBuf, session: PathBuf) -> Self {
        Self {
            root,
            home,
            session,
            overlay: None,
            instance: None,
            published_guide: None,
            variant_revision: 0,
            revision: 0,
            key: 0,
            saved_variant: None,
            cache_error: None,
            start_error: None,
        }
    }

    fn same_guide(&self, build: &Value) -> bool {
        self.published_guide.as_ref().is_some_and(|(id, source)| {
            build["bd"].as_str() == Some(id.as_str()) && &build["source"] == source
        })
    }

    pub(super) fn publish(&mut self, b: &Value, change: Change) -> Result<usize> {
        let id = b["bd"].as_str().ok_or("缺少攻略标识")?;
        let new_guide = matches!(change, Change::Guide(_));
        if !new_guide && !self.same_guide(b) {
            return Err("当前攻略已变更，请重新选择".into());
        }
        let revision = self.revision.checked_add(1).ok_or("会话修订已用尽")?;
        let (i, key, variant_revision) = match change {
            Change::Guide(i) => (i, revision, revision),
            Change::Variant(i) => (i, self.key, revision),
            Change::Preferences => {
                // A tray change may already be on disk but not yet polled by
                // the panel. Preserve it in the restart snapshot as well.
                let i = self
                    .reply(b)
                    .filter(|s| s.current.error.is_none())
                    .map(|s| s.current.variant)
                    .or(self.saved_variant)
                    .ok_or("尚未选择方案")?;
                (i, self.key, self.variant_revision)
            }
        };
        if i >= b["variants"].as_array().ok_or("配装缺少变体")?.len() {
            return Err("变体不存在".into());
        }
        let instance = match self.instance {
            Some(id) => id,
            None => session::InstanceId(GUID::new()?.to_u128()),
        };
        let selection = session::Selection {
            session_id: Some(instance),
            revision,
            variant_revision: Some(variant_revision),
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
        if new_guide {
            self.published_guide = Some((id.to_owned(), b["source"].clone()));
        }
        self.instance = Some(instance);
        self.revision = revision;
        self.variant_revision = variant_revision;
        self.key = key;
        Ok(i)
    }
    pub(super) fn select(&mut self, b: &Value, change: Change) -> Result<()> {
        let start = !matches!(change, Change::Preferences);
        let i = self.publish(b, change)?;
        // The child reads only the atomic selection. Let it initialize while
        // the desktop persists the full snapshot and updates the shelf.
        if start {
            self.start_error = self.ensure_running().err();
        }
        // Keep plans browsable and restartable even if the engine is absent.
        self.remember(b, i);
        if self.overlay.is_none() {
            self.instance = None;
        }
        Ok(())
    }
    fn reply(&self, current: &Value) -> Option<Snapshot> {
        let instance = self.instance?;
        if !self.same_guide(current) { return None; }
        let bytes = fs::read(self.session.join(session::STATUS_FILE)).ok()?;
        let mut snapshot: Snapshot = serde_json::from_slice(&bytes).ok()?;
        let reply = &snapshot.current;
        if reply.session_id != Some(instance)
            || reply.revision != self.revision
            || reply.bd != current["bd"].as_str()?
            || (reply.error.is_none() && current["variants"].get(reply.variant).is_none())
        {
            return None;
        }
        // A rejected selection can report the new revision with the old
        // variant. Keep its error for the panel, never accept its counters.
        if reply.error.is_some() {
            snapshot.quality = None;
        }
        Some(snapshot)
    }
    /// Reject old replies before persisting a tray choice or notifying the panel.
    pub(super) fn read_status(&mut self, current: &Value) -> Option<Value> {
        let snapshot = self.reply(current)?;
        self.adopt_variant(current, &snapshot);
        serde_json::to_value(snapshot).ok()
    }

    fn adopt_variant(&mut self, current: &Value, snapshot: &Snapshot) -> Option<usize> {
        let variant = snapshot.current.variant;
        if snapshot.current.error.is_none() && self.saved_variant != Some(variant) {
            self.remember(current, variant);
            return Some(variant);
        }
        None
    }

    pub(super) fn poll_exit(&mut self, current: &Value) -> io::Result<Option<OverlayExit>> {
        let Some(status) = self
            .overlay
            .as_mut()
            .map_or(Ok(None), |o| o.child.try_wait())?
        else {
            return Ok(None);
        };
        let (selected, quality) = self.take_final_status(current);
        self.overlay = None;
        Ok(Some(OverlayExit { status, selected, quality }))
    }

    // F10 and desktop shutdown can both beat the next poll. Read once
    // while still bound, without forwarding the exited overlay's page.
    fn take_final_status(&mut self, current: &Value) -> (Option<usize>, Option<OwnedQuality>) {
        let reply = self.reply(current);
        let owner = self.instance.take();
        let Some(reply) = reply else { return (None, None) };
        (self.adopt_variant(current, &reply), owner.zip(reply.quality))
    }

    pub(super) fn running(&self) -> bool {
        self.overlay.is_some()
    }

    pub(super) fn selection_instance(&self) -> Option<session::InstanceId> {
        self.instance
    }

    pub(super) fn startup_saved(&self, restored: &Startup) -> bool {
        restored.is_ok() && self.cache_error.is_none()
    }

    /// Keep an unsaved in-memory selection alive until the disk is writable.
    /// Acknowledging a warning in the panel is not a successful write.
    pub(super) fn saved_for_switch(&mut self, current: &Value) -> bool {
        if self.cache_error.is_some() {
            let Some(i) = self.saved_variant.filter(|&i| current["variants"].get(i).is_some()) else {
                return false;
            };
            self.remember(current, i);
        }
        self.cache_error.is_none()
    }

    fn ensure_running(&mut self) -> io::Result<()> {
        if self.overlay.is_none() {
            let id = self.instance.ok_or(io::ErrorKind::InvalidData)?;
            let job = create_job(id)?;
            let stop = self.session.join(session::STOP_FILE);
            if stop.exists() {
                fs::remove_file(stop)?;
            }
            let child = Command::new(self.root.join("bin/HongHUD-Overlay.exe"))
                .arg("--desktop")
                .arg(&self.session)
                .arg(session::INSTANCE_ARG)
                .arg(String::from(id))
                .current_dir(&self.root)
                .spawn()?;
            self.overlay = Some(Overlay { child, _job: job });
        }
        Ok(())
    }
    pub(super) fn remember(&mut self, build: &Value, variant: usize) {
        // A disk error must not roll the panel back after the overlay has switched.
        self.saved_variant = Some(variant);
        self.cache_error = build_cache::remember(&self.home, build, variant).err();
    }
    /// Keep the launch bound until its writer has stopped. An unpolled tray
    /// choice belongs to this exact revision; never publish a new selection
    /// or start another child just to persist it.
    pub(super) fn shutdown(&mut self, current: &Value) -> Option<OwnedQuality> {
        if self.overlay.is_none() {
            self.instance = None;
            return None;
        }
        self.stop_child();
        self.take_final_status(current).1
    }

    fn stop_child(&mut self) {
        if let Some(mut overlay) = self.overlay.take() {
            let child = &mut overlay.child;
            if matches!(child.try_wait(), Ok(Some(_))) { return; }
            if let Some(id) = self.instance {
                let _ = fs::write(self.session.join(session::STOP_FILE), String::from(id));
            }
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
        self.stop_child();
    }
}
