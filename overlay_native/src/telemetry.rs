mod log;
#[cfg(test)]
mod tests;

use crate::perf_settings;
use log::RollingLog;
use serde::Serialize;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PERIOD: Duration = Duration::from_secs(5);
const SETTINGS_POLL: Duration = Duration::from_millis(120);
static EXPORT: OnceLock<Option<Exporter>> = OnceLock::new();

enum Message {
    Sample(u32, &'static str, Option<u64>),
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

    fn switch(&self, generation: u32) -> u64 {
        self.0.swap(u64::from(generation) << 32, Ordering::Relaxed) & Self::DROPS_MASK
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
}

impl Exporter {
    fn spawn(path: PathBuf, settings: Option<PathBuf>, has_override: bool) -> io::Result<Self> {
        let generation = u32::from(settings.is_none());
        let sampling = Arc::new(Sampling(AtomicU64::new(u64::from(generation) << 32)));
        let worker_sampling = sampling.clone();
        let (tx, rx) = mpsc::sync_channel(2048);
        std::thread::Builder::new()
            .name("perf-export".into())
            .spawn(move || {
                run(
                    RollingLog::new(path),
                    settings,
                    has_override,
                    rx,
                    &worker_sampling,
                )
            })?;
        Ok(Self { tx, sampling })
    }

    fn record(&self, generation: u32, name: &'static str, micros: Option<u64>) {
        if self.sampling.generation() == generation
            && matches!(
                self.tx.try_send(Message::Sample(generation, name, micros)),
                Err(TrySendError::Full(_))
            )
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
    settings: Option<PathBuf>,
    has_override: bool,
    rx: Receiver<Message>,
    sampling: &Sampling,
) {
    let mut next_settings = Instant::now();
    let mut window = Instant::now();
    let mut stages = BTreeMap::<_, Samples>::new();
    let mut generation = sampling.generation();
    loop {
        if let Some(path) = settings
            .as_deref()
            .filter(|_| Instant::now() >= next_settings)
        {
            next_settings = Instant::now() + SETTINGS_POLL;
            if let Ok(preference) = perf_settings::read_preference(path) {
                let enabled = perf_settings::enabled(preference, has_override);
                if enabled != (generation & 1 != 0) {
                    generation = generation.wrapping_add(1);
                    let dropped = sampling.switch(generation);
                    if enabled {
                        log.reopen();
                    } else {
                        write_window(&mut log, &mut stages, window, dropped);
                    }
                    window = Instant::now();
                }
            }
        }

        let enabled = generation & 1 != 0;
        let mut timeout = if enabled {
            PERIOD.saturating_sub(window.elapsed())
        } else {
            PERIOD
        };
        if settings.is_some() {
            timeout = timeout.min(next_settings.saturating_duration_since(Instant::now()));
        }
        let message = rx.recv_timeout(timeout);
        match &message {
            Ok(Message::Sample(session, name, micros)) if enabled && *session == generation => {
                let stage = stages.entry(*name).or_default();
                stage.count += 1;
                stage.times.extend(micros);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            _ => {}
        }
        if enabled && (window.elapsed() >= PERIOD || matches!(message, Ok(Message::Flush(_)))) {
            write_window(&mut log, &mut stages, window, sampling.take_drops());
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
        unix_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
        window_ms: window.elapsed().as_millis() as u64,
        dropped,
        stages: stages
            .iter_mut()
            .filter(|(_, stage)| stage.count != 0)
            .map(|(&name, samples)| (name, samples.summarize()))
            .collect(),
    };
    // A transient disk error should not disable future recording.
    let _ = log.write(&summary);
}

pub fn configure_desktop(home: &Path) {
    EXPORT.get_or_init(|| {
        let override_path = perf_settings::environment_path();
        Exporter::spawn(
            perf_settings::log_path(home, override_path.as_deref()),
            Some(home.join(perf_settings::SETTINGS_FILE)),
            override_path.is_some(),
        )
        .ok()
    });
}

fn exporter() -> Option<&'static Exporter> {
    EXPORT
        .get_or_init(|| Exporter::spawn(perf_settings::environment_path()?, None, true).ok())
        .as_ref()
}

#[derive(Default)]
struct Samples {
    count: u64,
    times: Vec<u64>,
}

impl Samples {
    fn summarize(&mut self) -> Stage {
        self.times.sort_unstable();
        let percentile = |p: usize| {
            self.times
                .get((self.times.len() * p).div_ceil(100).saturating_sub(1))
                .copied()
        };
        let stats = Stage {
            count: std::mem::take(&mut self.count),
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
    p50_us: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    p95_us: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_us: Option<u64>,
}

#[derive(Serialize)]
struct Window {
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
