//! Local diagnostics only. Neither events nor these detailed samples leave the machine.
#[cfg(test)]
mod tests;

use crate::capture::{ReadbackGroup, ReadbackTransfer};
use crate::diagnostics_log::{self, RollingLog};
use crate::diagnostics_settings::{self, Settings, Sharing};
pub use diagnostics_log::Level;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const PERIOD: Duration = diagnostics_log::WRITE_INTERVAL;
const SETTINGS_POLL: Duration = Duration::from_millis(120);
static EXPORT: OnceLock<Option<Exporter>> = OnceLock::new();

enum Message {
    Sample(u32, &'static str, Option<u64>),
    Bytes(u32, &'static str, u64),
    Readback(u32, ReadbackTransfer),
    Event(u32, serde_json::Value),
    Flush(SyncSender<()>),
}

// The high bits hold the generation (odd while recording). Keeping its drop
// counter in the same atomic prevents a queued producer from counting a drop
// against a later recording after an off/on transition.
struct Sampling(AtomicU64);

impl Sampling {
    const DROPS_MASK: u64 = u32::MAX as u64;

    fn generation(&self) -> u32 {
        (self.0.load(Ordering::Relaxed) >> 32) as u32
    }

    fn enabled_generation(&self) -> Option<u32> {
        let generation = self.generation();
        (generation & 1 != 0).then_some(generation)
    }

    fn switch(&self, generation: u32) {
        self.0.store(u64::from(generation) << 32, Ordering::Relaxed);
    }

    fn take_drops(&self) -> u64 {
        self.0.fetch_and(!Self::DROPS_MASK, Ordering::Relaxed) & Self::DROPS_MASK
    }

    fn drop_sample(&self, generation: u32) {
        let mut state = self.0.load(Ordering::Relaxed);
        while state >> 32 == u64::from(generation) && state & Self::DROPS_MASK != Self::DROPS_MASK {
            match self.0.compare_exchange_weak(
                state,
                state + 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(current) => state = current,
            }
        }
    }
}

struct Exporter {
    tx: SyncSender<Message>,
    sampling: Arc<Sampling>,
    settings: Arc<Mutex<Settings>>,
    last_event: Mutex<(u32, diagnostics_log::Events)>,
}

struct Config {
    settings: Option<PathBuf>,
    standalone: bool,
}

impl Config {
    fn read(&self) -> io::Result<Settings> {
        let result = self
            .settings
            .as_deref()
            .map_or_else(|| Ok(Settings::default()), Settings::read);
        if self.standalone
            && result.as_ref().is_err_and(|error| {
                matches!(
                    error.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                )
            })
        {
            return Ok(Settings::default());
        }
        result
    }

    fn enabled(&self, settings: Settings) -> bool {
        self.standalone || settings.enabled()
    }

    fn limit(&self) -> io::Result<Option<usize>> {
        let settings = self.read()?;
        Ok(self.enabled(settings).then(|| settings.max_bytes()))
    }
}

impl Exporter {
    fn spawn(path: PathBuf, config: Config) -> io::Result<Self> {
        let initial = config.read();
        let generation = u32::from(
            initial
                .as_ref()
                .is_ok_and(|&settings| config.enabled(settings)),
        );
        let sampling = Arc::new(Sampling(AtomicU64::new(u64::from(generation) << 32)));
        let worker_sampling = sampling.clone();
        // Publish all desktop options together. Disk reads stay on the worker.
        let settings = Arc::new(Mutex::new(initial.as_ref().copied().unwrap_or_default()));
        let worker_settings = settings.clone();
        let (tx, rx) = mpsc::sync_channel(2048);
        std::thread::Builder::new()
            .name("diagnostics-export".into())
            .spawn(move || {
                run(
                    RollingLog::new(path),
                    config,
                    initial.unwrap_or_default(),
                    rx,
                    &worker_sampling,
                    &worker_settings,
                )
            })?;
        Ok(Self {
            tx,
            sampling,
            settings,
            last_event: Mutex::default(),
        })
    }

    fn event(&self, level: Level, event: &'static str, message: impl Display) -> bool {
        let Some(generation) = self.sampling.enabled_generation() else {
            return false;
        };
        let record = {
            let mut recent = self.last_event.lock().unwrap();
            if self.sampling.generation() != generation {
                return false;
            }
            if recent.0 != generation {
                *recent = (generation, diagnostics_log::Events::default());
            }
            let Some(row) = recent.1.accept(level, event, message) else {
                return false;
            };
            row
        };
        if self.tx.try_send(Message::Event(generation, record)).is_err() {
            self.sampling.drop_sample(generation);
            return false;
        }
        true
    }

    fn record(&self, generation: u32, name: &'static str, micros: Option<u64>) {
        self.enqueue(generation, Message::Sample(generation, name, micros));
    }

    fn enqueue(&self, generation: u32, message: Message) {
        if self.sampling.generation() == generation
            && matches!(self.tx.try_send(message), Err(TrySendError::Full(_)))
        {
            self.sampling.drop_sample(generation);
        }
    }

    fn flush(&self) {
        let (done, rx) = mpsc::sync_channel(1);
        if self.tx.try_send(Message::Flush(done)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_millis(250));
        }
    }
}

fn run(
    mut log: RollingLog,
    config: Config,
    mut applied: Settings,
    rx: Receiver<Message>,
    sampling: &Sampling,
    current_settings: &Mutex<Settings>,
) {
    let mut next_settings = Instant::now();
    let mut last_file = None;
    let mut window = Instant::now();
    let mut stages = BTreeMap::<_, Samples>::new();
    let mut generation = sampling.generation();
    loop {
        if config.settings.is_some() && Instant::now() >= next_settings {
            next_settings = Instant::now() + SETTINGS_POLL;
            // Most polls only need a timestamp. Always recheck the effective
            // switch and limit under the interprocess lock before appending.
            let stamp = config.settings.as_deref().and_then(|p| std::fs::metadata(p).ok())
                .and_then(|m| Some((m.modified().ok()?, m.len())));
            // A failed withdrawal can create a stop marker without modifying
            // settings.json. Only an active grant needs to check for it.
            let revoked = !config.standalone
                && matches!(applied.sharing, Sharing::Accepted(_))
                && config.settings.as_deref().is_some_and(Sharing::blocked);
            if last_file != Some(stamp) || revoked {
                let Ok(settings) = config.read() else {
                    if !config.standalone {
                        // A stop marker is authoritative even while the
                        // settings file is unreadable. Otherwise pause only.
                        if config.settings.as_deref().is_some_and(|p| {
                            std::fs::symlink_metadata(Sharing::stop_file(p)).is_ok()
                        }) {
                            crate::quality::set_sharing(Sharing::Declined);
                        } else {
                            crate::quality::pause();
                        }
                    }
                    last_file = None;
                    continue;
                };
                *current_settings.lock().unwrap() = settings;
                if !config.standalone {
                    crate::quality::set_sharing(settings.sharing);
                }
                let enabled = config.enabled(settings);
                if enabled != (generation & 1 != 0) {
                    generation = generation.wrapping_add(1);
                    sampling.switch(generation);
                    log.discard();
                    stages.clear();
                    window = Instant::now();
                }
                if settings.max_mb == applied.max_mb
                    || log
                        .maintain(|| Ok(Some(config.read()?.max_bytes())))
                        .is_ok()
                {
                    last_file = Some(stamp);
                    applied = settings;
                }
            }
        }

        let enabled = generation & 1 != 0;
        let mut timeout = if enabled {
            PERIOD.saturating_sub(window.elapsed())
        } else {
            PERIOD
        };
        if config.settings.is_some() {
            timeout = timeout.min(next_settings.saturating_duration_since(Instant::now()));
        }
        let message = rx.recv_timeout(timeout);
        match &message {
            Ok(Message::Sample(session, name, micros)) if enabled && *session == generation => {
                stages.entry(*name).or_default().push(*micros, None);
            }
            Ok(Message::Bytes(session, name, bytes)) if enabled && *session == generation => {
                stages.entry(*name).or_default().push(None, Some(*bytes));
            }
            Ok(Message::Readback(session, transfer)) if enabled && *session == generation => {
                record_readback(&mut stages, *transfer);
            }
            Ok(Message::Event(session, record)) if enabled && *session == generation => {
                if log.queue(record).unwrap_or(false) {
                    let _ = log.flush(|| config.limit());
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = log.flush(|| config.limit());
                break;
            },
            _ => {}
        }
        if enabled && (window.elapsed() >= PERIOD || matches!(message, Ok(Message::Flush(_)))) {
            write_window(
                &mut log,
                &mut stages,
                window,
                sampling.take_drops(),
            );
            let _ = log.flush(|| config.limit());
            window = Instant::now();
        }
        if let Ok(Message::Flush(done)) = message {
            let _ = done.send(());
        }
    }
}

fn write_window(
    log: &mut RollingLog,
    stages: &mut BTreeMap<&'static str, Samples>,
    window: Instant,
    dropped: u64,
) {
    if dropped == 0 && stages.values().all(|stage| stage.count == 0) {
        return;
    }
    let summary = Window {
        kind: "perf",
        unix_ms: diagnostics_settings::unix_ms(),
        window_ms: window.elapsed().as_millis() as u64,
        dropped,
        stages: stages
            .iter_mut()
            .filter(|(_, stage)| stage.count != 0)
            .map(|(&name, samples)| (name, samples.summarize()))
            .collect(),
    };
    // A transient disk error should not disable future recording.
    let _ = log.queue(&summary);
}

pub fn configure_desktop(home: &Path) {
    EXPORT.get_or_init(|| {
        let override_path = diagnostics_settings::environment_path();
        Exporter::spawn(
            diagnostics_settings::log_path(home, override_path.as_deref()),
            Config {
                settings: Some(home.join(diagnostics_settings::SETTINGS_FILE)),
                standalone: false,
            },
        )
        .ok()
    });
}

pub(crate) fn desktop_settings() -> Settings {
    exporter().map(|e| *e.settings.lock().unwrap()).unwrap_or_default()
}

fn exporter() -> Option<&'static Exporter> {
    EXPORT
        .get_or_init(|| {
            let path = diagnostics_settings::environment_path()?;
            let settings = std::env::var_os("LOCALAPPDATA").map(|home| {
                PathBuf::from(home)
                    .join("HongHUD-D4")
                    .join(diagnostics_settings::SETTINGS_FILE)
            });
            Exporter::spawn(
                path,
                Config {
                    settings,
                    standalone: true,
                },
            )
            .ok()
        })
        .as_ref()
}

#[derive(Default)]
struct Samples {
    count: u64,
    times: Vec<u64>,
    bytes: Option<u64>,
}

impl Samples {
    fn push(&mut self, micros: Option<u64>, bytes: Option<u64>) {
        self.count += 1;
        self.times.extend(micros);
        if let Some(n) = bytes {
            *self.bytes.get_or_insert(0) += n;
        }
    }

    fn summarize(&mut self) -> Stage {
        self.times.sort_unstable();
        let percentile = |p: usize| {
            self.times
                .get((self.times.len() * p).div_ceil(100).saturating_sub(1))
                .copied()
        };
        let stats = Stage {
            count: std::mem::take(&mut self.count),
            bytes: self.bytes.take(),
            p50_us: percentile(50),
            p95_us: percentile(95),
            max_us: self.times.last().copied(),
        };
        self.times.clear();
        stats
    }
}

#[derive(Serialize)]
struct Stage {
    count: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    p50_us: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    p95_us: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_us: Option<u64>,
}

#[derive(Serialize)]
struct Window {
    kind: &'static str,
    unix_ms: u64,
    window_ms: u64,
    dropped: u64,
    stages: BTreeMap<&'static str, Stage>,
}

pub fn count(name: &'static str) {
    let Some(exporter) = exporter() else {
        return;
    };
    if let Some(generation) = exporter.sampling.enabled_generation() {
        exporter.record(generation, name, None);
    }
}

pub(crate) fn readback(start: SampleTime, transfer: ReadbackTransfer) {
    if let Some(exporter) = exporter() {
        exporter.enqueue(start.generation, Message::Readback(start.generation, transfer));
    }
}

// Keep Map and copy together, including when the five-second window rolls over.
// A failed Map has no copy. A rejected mapping still has a pitch and Unmap time,
// but contributes no pixels. Only the worker expands a transfer into counters.
fn record_readback(stages: &mut BTreeMap<&'static str, Samples>, transfer: ReadbackTransfer) {
    use ReadbackGroup::*;
    let mut add = |key, micros, bytes| stages.entry(key).or_default().push(micros, bytes);
    let group = transfer.group.map(|g| match g {
        First => ("capture_wgc_map_first", "capture_wgc_copy_first"),
        Rebuilt => ("capture_wgc_map_rebuilt", "capture_wgc_copy_rebuilt"),
        Steady => ("capture_wgc_map_steady", "capture_wgc_copy_steady"),
    });
    let map = Some(transfer.map_ns / 1000);
    add("capture_wgc_map", map, None);
    if let Some((name, _)) = group {
        add(name, map, None);
    }
    let Some(copy_ns) = transfer.copy_ns else {
        add("capture_wgc_map_failed", None, None);
        return;
    };
    add("capture_wgc_row_pitch", None, Some(transfer.pitch.into()));
    let copy = Some(copy_ns / 1000);
    let bytes = Some(transfer.payload as u64);
    add("capture_wgc_copy", copy, None);
    if let Some((_, name)) = group {
        add(name, copy, bytes);
    }
    if transfer.payload == 0 {
        add("capture_wgc_copy_failed", None, None);
        return;
    }
    add("capture_wgc_bgra", None, bytes);
    if transfer.padded {
        add("capture_wgc_padded", None, None);
    }
    if transfer.grew {
        add("capture_wgc_grew", None, None);
    }
}

/// Sum payload bytes separately from durations. Each call represents one transfer.
pub(crate) fn bytes(name: &'static str, len: usize) {
    if let Some(exporter) = exporter() {
        if let Some(generation) = exporter.sampling.enabled_generation() {
            exporter.enqueue(generation, Message::Bytes(generation, name, len as u64));
        }
    }
}

pub fn event(level: Level, event: &'static str, message: impl Display) -> bool {
    exporter().is_some_and(|exporter| exporter.event(level, event, message))
}

pub struct SampleTime {
    started: Instant,
    generation: u32,
}

pub fn start() -> Option<SampleTime> {
    Some(SampleTime {
        generation: exporter()?.sampling.enabled_generation()?,
        started: Instant::now(),
    })
}

pub fn elapsed(name: &'static str, start: Option<SampleTime>) {
    let Some(start) = start else {
        return;
    };
    if let Some(exporter) = exporter() {
        exporter.record(
            start.generation,
            name,
            Some(start.started.elapsed().as_micros() as u64),
        );
    }
}

pub fn span(name: &'static str) -> Span {
    Span(name, start())
}

pub struct Span(&'static str, Option<SampleTime>);

impl Drop for Span {
    fn drop(&mut self) {
        elapsed(self.0, self.1.take());
    }
}

pub fn flush() {
    if let Some(exporter) = exporter() {
        exporter.flush();
    }
}
