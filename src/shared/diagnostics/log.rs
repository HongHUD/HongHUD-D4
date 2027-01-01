use serde::Serialize;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs::{self, File, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

use crate::diagnostics_settings::unix_ms;

pub const WRITE_INTERVAL: Duration = Duration::from_secs(5);
const BATCH_BYTES: usize = 64 * 1024;
// Only diagnostics workers wait on this mutex. A rotation validates an
// entire suffix and syncs it to disk, which can exceed a fast UI deadline.
// Exit and settings callers keep their own shorter acknowledgement limits.
const WRITER_WAIT_MS: u32 = 2_000;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Warn,
    Error,
}

pub fn record(level: Level, event: &str, message: &str) -> Value {
    let level = match level {
        Level::Info => "info",
        Level::Warn => "warn",
        Level::Error => "error",
    };
    // A system error can contain a URL, a private share or a local profile path.
    let message: String = if ["://", ":\\", ":/", "\\\\", "?bd="]
        .iter()
        .any(|s| message.contains(s))
    {
        "地址或路径已隐藏".into()
    } else {
        message.chars().take(512).collect()
    };
    json!({"kind":"log", "unix_ms":unix_ms(), "level":level, "event":event, "message":message})
}

/// Limit before formatting. Event names are fixed at the call sites.
#[derive(Default)]
pub struct Events {
    recent: BTreeMap<(Level, &'static str), (Instant, u32)>,
}

impl Events {
    pub fn accept(
        &mut self,
        level: Level,
        event: &'static str,
        message: impl Display,
    ) -> Option<Value> {
        let now = Instant::now();
        let seconds = if level == Level::Info { 1 } else { 30 };
        if let Some((last, skipped)) = self.recent.get_mut(&(level, event)) {
            if now.duration_since(*last) < Duration::from_secs(seconds) {
                *skipped = skipped.saturating_add(1);
                return None;
            }
        }
        let mut value = record(level, event, &message.to_string());
        if let Some((_, n)) = self.recent.insert((level, event), (now, 0)) {
            if n != 0 {
                value["suppressed"] = n.into();
            }
        }
        Some(value)
    }
}

pub struct RollingLog {
    path: PathBuf,
    recovered: bool,
    pending: Vec<u8>,
}

impl RollingLog {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            recovered: false,
            pending: Vec::new(),
        }
    }

    /// Called only on the diagnostics worker. All rows in a batch share one
    /// lock, settings check, rotation, open and append.
    pub fn queue(&mut self, record: &impl Serialize) -> io::Result<bool> {
        let start = self.pending.len();
        if let Err(error) = serde_json::to_writer(&mut self.pending, record) {
            self.pending.truncate(start);
            return Err(error.into());
        }
        self.pending.push(b'\n');
        Ok(self.pending.len() >= BATCH_BYTES)
    }

    pub fn discard(&mut self) {
        self.pending.clear();
    }

    pub fn flush(&mut self, limit: impl FnOnce() -> io::Result<Option<usize>>) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let mut bytes = std::mem::take(&mut self.pending);
        let result = self.with_limit(&bytes, limit);
        // Never accumulate a retry backlog on disk failure or an opt-out.
        bytes.clear();
        self.pending = bytes;
        result
    }

    #[cfg(test)]
    pub fn write(
        &mut self,
        record: &impl Serialize,
        limit: impl FnOnce() -> io::Result<Option<usize>>,
    ) -> io::Result<()> {
        self.queue(record)?;
        self.flush(limit)
    }

    pub fn maintain(
        &mut self,
        limit: impl FnOnce() -> io::Result<Option<usize>>,
    ) -> io::Result<()> {
        self.with_limit(&[], limit)
    }

    fn with_limit(
        &mut self,
        line: &[u8],
        limit: impl FnOnce() -> io::Result<Option<usize>>,
    ) -> io::Result<()> {
        let _lock = LogLock::acquire(&self.path)?;
        let Some(max_bytes) = limit()? else {
            self.recovered = false;
            return Ok(());
        };
        if line.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "diagnostic record exceeds the log limit",
            ));
        }
        let result = self.append(line, max_bytes);
        self.recovered = result.is_ok();
        result
    }

    fn append(&self, line: &[u8], max_bytes: usize) -> io::Result<()> {
        let mut file = match OpenOptions::new()
            .create(!line.is_empty())
            .truncate(false)
            .read(true)
            .write(true)
            .open(&self.path)
        {
            Ok(file) => file,
            Err(error) if line.is_empty() && error.kind() == io::ErrorKind::NotFound => {
                return Ok(())
            }
            Err(error) => return Err(error),
        };
        let len = file.metadata()?.len();
        let available = max_bytes - line.len();
        let rotating = len > available as u64;
        if rotating || !self.recovered || line.is_empty() || has_partial_tail(&mut file, len)? {
            let budget = if rotating {
                (max_bytes * 3 / 4).min(available)
            } else {
                available
            };
            let (history, changed) = complete_suffix(&mut file, len, budget)?;
            if changed {
                drop(file);
                return replace(&self.path, &history, line);
            }
        }

        if line.is_empty() {
            return Ok(());
        }
        file.seek(SeekFrom::End(0))?;
        if let Err(error) = file.write_all(line) {
            // Recover on the next open if the disk error also prevents truncating.
            let _ = file.set_len(len);
            return Err(error);
        }
        Ok(())
    }
}

fn has_partial_tail(file: &mut File, len: u64) -> io::Result<bool> {
    if len == 0 {
        return Ok(false);
    }
    let mut last = [0];
    file.seek(SeekFrom::End(-1))?;
    file.read_exact(&mut last)?;
    Ok(last[0] != b'\n')
}

fn complete_suffix(file: &mut File, len: u64, budget: usize) -> io::Result<(Vec<u8>, bool)> {
    let end = complete_end(file, len)?;
    let start = end.saturating_sub(budget as u64);
    let mut starts_at_boundary = true;
    if start != 0 {
        file.seek(SeekFrom::Start(start - 1))?;
        let mut previous_byte = [0];
        file.read_exact(&mut previous_byte)?;
        starts_at_boundary = previous_byte[0] == b'\n';
    } else {
        file.seek(SeekFrom::Start(0))?;
    }
    let mut bytes = Vec::with_capacity((end - start) as usize);
    file.take(end - start).read_to_end(&mut bytes)?;
    let first = if starts_at_boundary {
        0
    } else {
        bytes
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(bytes.len(), |index| index + 1)
    };
    let mut complete = Vec::with_capacity(bytes.len() - first);
    let mut changed = start != 0 || end != len;
    for line in bytes[first..].split_inclusive(|&byte| byte == b'\n') {
        let Ok(mut value) = serde_json::from_slice::<Value>(line) else {
            changed = true;
            continue;
        };
        // An override may still contain untagged summaries from the prior format.
        if value.get("kind").is_none()
            && value["stages"].is_object()
            && value["unix_ms"].is_u64()
            && value["window_ms"].is_u64()
            && value["dropped"].is_u64()
        {
            value["kind"] = json!("perf");
            serde_json::to_writer(&mut complete, &value)?;
            complete.push(b'\n');
            changed = true;
        } else {
            complete.extend_from_slice(line);
        }
    }
    if complete.len() > budget {
        let skip = complete[complete.len() - budget - 1..]
            .iter()
            .position(|&byte| byte == b'\n')
            .unwrap()
            + complete.len()
            - budget;
        complete.drain(..skip);
    }
    Ok((complete, changed))
}

fn complete_end(file: &mut File, mut end: u64) -> io::Result<u64> {
    let mut bytes = [0; 4096];
    while end != 0 {
        let start = end.saturating_sub(bytes.len() as u64);
        let chunk = &mut bytes[..(end - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(chunk)?;
        if let Some(last) = chunk.iter().rposition(|&byte| byte == b'\n') {
            return Ok(start + last as u64 + 1);
        }
        end = start;
    }
    Ok(0)
}

fn replace(path: &Path, history: &[u8], line: &[u8]) -> io::Result<()> {
    let mut pending = path.as_os_str().to_owned();
    pending.push(".pending");
    let pending = PathBuf::from(pending);
    let mut output = File::create(&pending)?;
    let result = output
        .write_all(history)
        .and_then(|()| output.write_all(line))
        .and_then(|()| output.sync_all());
    drop(output);
    let result = result.and_then(|()| fs::rename(&pending, path));
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

// All writers hold the same named mutex across the settings lookup, size
// check, append, and replacement. Windows releases it if a writer exits.
struct LogLock(HANDLE);

impl LogLock {
    fn acquire(path: &Path) -> io::Result<Self> {
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let absolute = parent.canonicalize()?.join(name);
        let mut hash = DefaultHasher::new();
        absolute.to_string_lossy().to_lowercase().hash(&mut hash);
        let name: Vec<u16> = format!("Global\\HongHUD-D4-Diagnostics-{:016x}", hash.finish())
            .encode_utf16()
            .chain([0])
            .collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
            .map_err(io::Error::other)?;
        match unsafe { WaitForSingleObject(handle, WRITER_WAIT_MS) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            result => {
                let error = if result == WAIT_TIMEOUT {
                    io::ErrorKind::TimedOut.into()
                } else {
                    io::Error::last_os_error()
                };
                let _ = unsafe { CloseHandle(handle) };
                Err(error)
            }
        }
    }
}

impl Drop for LogLock {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_rotation_preserves_queued_rows_and_rechecks_opt_out() {
        let path = std::env::temp_dir().join(format!(
            "hud-slow-{}-{}.jsonl",
            std::process::id(),
            unix_ms()
        ));
        let lock = LogLock::acquire(&path).unwrap();
        let enabled = std::sync::atomic::AtomicBool::new(true);
        let barrier = std::sync::Barrier::new(3);
        std::thread::scope(|threads| {
            for revocable in [false, true] {
                let (path, barrier, enabled) = (path.clone(), &barrier, &enabled);
                threads.spawn(move || {
                    let mut writer = RollingLog::new(path);
                    writer.queue(&json!({"revocable":revocable})).unwrap();
                    barrier.wait();
                    writer
                        .flush(|| {
                            let allowed =
                                !revocable || enabled.load(std::sync::atomic::Ordering::Acquire);
                            Ok(allowed.then_some(1024))
                        })
                        .unwrap();
                });
            }
            barrier.wait();
            std::thread::sleep(Duration::from_millis(300));
            enabled.store(false, std::sync::atomic::Ordering::Release);
            drop(lock);
        });
        let rows = fs::read_to_string(&path).unwrap();
        assert_eq!(rows.lines().count(), 1);
        assert_eq!(
            serde_json::from_str::<Value>(&rows).unwrap(),
            json!({"revocable":false})
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn one_batch_takes_one_lock_and_empty_flushes_do_no_io() {
        let path = std::env::temp_dir().join(format!(
            "hud-batch-{}-{}.jsonl",
            std::process::id(),
            unix_ms()
        ));
        let mut log = RollingLog::new(path.clone());
        for i in 0..200 {
            assert!(!log.queue(&json!({"kind":"log","index":i})).unwrap());
        }
        assert!(!path.exists());
        let mut checks = 0;
        for _ in 0..3 {
            log.flush(|| {
                checks += 1;
                Ok(Some(1024 * 1024))
            })
            .unwrap();
        }
        assert_eq!(checks, 1);
        let rows = fs::read_to_string(&path).unwrap();
        assert_eq!(rows.lines().count(), 200);
        for (i, row) in rows.lines().enumerate() {
            assert_eq!(serde_json::from_str::<Value>(row).unwrap()["index"], i);
        }
        log.queue(&json!({"discard":1})).unwrap();
        log.discard();
        log.flush(|| panic!("discarded data must not touch the file"))
            .unwrap();
        log.write(&json!({"discard":2}), || Ok(None)).unwrap();
        assert_eq!(rows, fs::read_to_string(&path).unwrap());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn repeated_events_are_counted_and_paths_are_removed() {
        let mut events = Events::default();
        for text in [
            "https://example.invalid/share",
            r"C:\Users\example\data",
            r"\\server\share",
        ] {
            assert_eq!(
                record(Level::Error, "failure", text)["message"],
                "地址或路径已隐藏"
            );
        }
        assert!(events.accept(Level::Info, "ready", "ok").is_some());
        for _ in 0..100 {
            assert!(events.accept(Level::Info, "ready", "repeated").is_none());
        }
        assert!(events.accept(Level::Error, "ready", "error").is_some());
        events.recent.get_mut(&(Level::Info, "ready")).unwrap().0 -= Duration::from_secs(2);
        assert_eq!(
            events.accept(Level::Info, "ready", "next").unwrap()["suppressed"],
            100
        );
    }
}
