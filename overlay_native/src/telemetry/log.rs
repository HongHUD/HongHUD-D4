use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

const MAX_BYTES: usize = 1024 * 1024;
const RETAIN_BYTES: usize = 768 * 1024;

pub(super) struct RollingLog {
    path: PathBuf,
    recovered: bool,
}

impl RollingLog {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            recovered: false,
        }
    }

    pub(super) fn reopen(&mut self) {
        self.recovered = false;
    }

    pub(super) fn write(&mut self, record: &impl Serialize) -> io::Result<()> {
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        if line.len() > MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "performance telemetry record exceeds the log limit",
            ));
        }
        let result = self.append(&line);
        self.recovered = result.is_ok();
        result
    }

    fn append(&self, line: &[u8]) -> io::Result<()> {
        let _lock = LogLock::acquire(&self.path)?;
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&self.path)?;
        let len = file.metadata()?.len();
        let available = MAX_BYTES - line.len();
        let rotating = len > available as u64;
        if rotating || !self.recovered || has_partial_tail(&mut file, len)? {
            let budget = if rotating {
                RETAIN_BYTES.min(available)
            } else {
                available
            };
            let history = complete_suffix(&mut file, len, budget)?;
            if rotating || history.len() as u64 != len {
                drop(file);
                return replace(&self.path, &history, line);
            }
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

fn complete_suffix(file: &mut File, len: u64, budget: usize) -> io::Result<Vec<u8>> {
    let start = len.saturating_sub(budget as u64);
    let mut starts_at_boundary = true;
    if start != 0 {
        file.seek(SeekFrom::Start(start - 1))?;
        let mut previous_byte = [0];
        file.read_exact(&mut previous_byte)?;
        starts_at_boundary = previous_byte[0] == b'\n';
    } else {
        file.seek(SeekFrom::Start(0))?;
    }
    let mut bytes = Vec::with_capacity((len - start) as usize);
    file.take(len - start).read_to_end(&mut bytes)?;
    let first = if starts_at_boundary {
        0
    } else {
        bytes
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(bytes.len(), |index| index + 1)
    };
    let mut complete = Vec::with_capacity(bytes.len() - first);
    for line in bytes[first..].split_inclusive(|&byte| byte == b'\n') {
        if line.ends_with(b"\n") && serde_json::from_slice::<serde_json::Value>(line).is_ok() {
            complete.extend_from_slice(line);
        }
    }
    Ok(complete)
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

// A standalone overlay may use the same override path as a desktop overlay.
// Hold a named mutex across the size check, append, and any file replacement.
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
        let name: Vec<u16> = format!("Local\\HongHUD-D4-PerfLog-{:016x}", hash.finish())
            .encode_utf16()
            .chain([0])
            .collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
            .map_err(io::Error::other)?;
        match unsafe { WaitForSingleObject(handle, 200) } {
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
