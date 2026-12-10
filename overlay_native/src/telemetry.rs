use serde::Serialize;
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PERIOD: Duration = Duration::from_secs(5);
static EXPORT: OnceLock<Option<SyncSender<Message>>> = OnceLock::new();
static DROPPED: AtomicU64 = AtomicU64::new(0);

enum Message {
    Sample(&'static str, Option<u64>),
    Flush(SyncSender<()>),
}

fn exporter() -> Option<&'static SyncSender<Message>> {
    EXPORT
        .get_or_init(|| {
            let path = std::env::var_os("D4_PERF_LOG")?;
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()?;
            let (tx, rx) = mpsc::sync_channel(2048);
            std::thread::Builder::new()
                .name("perf-export".into())
                .spawn(move || {
                    let mut writer = BufWriter::new(file);
                    let mut window = Instant::now();
                    let mut stages = BTreeMap::<_, Samples>::new();
                    loop {
                        let message = rx.recv_timeout(PERIOD.saturating_sub(window.elapsed()));
                        match &message {
                            Ok(Message::Sample(name, micros)) => {
                                let stage = stages.entry(*name).or_default();
                                stage.count += 1;
                                stage.times.extend(micros);
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            _ => {}
                        }
                        if window.elapsed() >= PERIOD || matches!(message, Ok(Message::Flush(_))) {
                            if !stages.is_empty() {
                                let summary = Window {
                                    unix_ms: SystemTime::now()
                                        .duration_since(UNIX_EPOCH)
                                        .unwrap_or_default()
                                        .as_millis()
                                        as u64,
                                    window_ms: window.elapsed().as_millis() as u64,
                                    dropped: DROPPED.swap(0, Ordering::Relaxed),
                                    stages: stages
                                        .iter_mut()
                                        .filter(|(_, s)| s.count != 0)
                                        .map(|(&name, samples)| (name, samples.summarize()))
                                        .collect(),
                                };
                                if serde_json::to_writer(&mut writer, &summary).is_err()
                                    || writer
                                        .write_all(b"\n")
                                        .and_then(|_| writer.flush())
                                        .is_err()
                                {
                                    break;
                                }
                            }
                            window = Instant::now();
                        }
                        if let Ok(Message::Flush(done)) = message {
                            let _ = done.send(());
                        }
                    }
                })
                .ok()?;
            Some(tx)
        })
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

fn record(name: &'static str, micros: Option<u64>) {
    if let Some(tx) = exporter() {
        if matches!(
            tx.try_send(Message::Sample(name, micros)),
            Err(TrySendError::Full(_))
        ) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub fn count(name: &'static str) {
    record(name, None);
}

pub fn start() -> Option<Instant> {
    exporter().map(|_| Instant::now())
}

pub fn elapsed(name: &'static str, start: Option<Instant>) {
    if let Some(start) = start {
        record(name, Some(start.elapsed().as_micros() as u64));
    }
}

pub fn span(name: &'static str) -> Span {
    Span(name, start())
}

pub struct Span(&'static str, Option<Instant>);

impl Drop for Span {
    fn drop(&mut self) {
        elapsed(self.0, self.1);
    }
}

pub fn flush() {
    if let Some(tx) = exporter() {
        let (done, rx) = mpsc::sync_channel(1);
        if tx.try_send(Message::Flush(done)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_millis(250));
        }
    }
}
