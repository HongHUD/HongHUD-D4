//! Diagnostic overlay copy only. Never linked by either product crate.
use std::{
    fs::{self, File},
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{sync_channel, SyncSender},
        OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

static START: OnceLock<Instant> = OnceLock::new();
static PAD: AtomicU64 = AtomicU64::new(0);

pub fn us(t: Instant) -> u64 {
    t.saturating_duration_since(*START.get_or_init(Instant::now))
        .as_micros() as u64
}

pub fn pad() {
    PAD.store(us(Instant::now()), Ordering::Relaxed);
}

pub fn last_pad() -> u64 {
    PAD.load(Ordering::Relaxed)
}

struct Run {
    log: File,
    start: Instant,
    last: Instant,
    seq: u32,
    bytes: u64,
}

pub struct Probe {
    root: PathBuf,
    poll: Instant,
    request: String,
    run: Option<Run>,
    tx: Option<SyncSender<(PathBuf, Vec<u8>)>>,
    worker: Option<JoinHandle<()>>,
}

impl Probe {
    pub fn new() -> Self {
        let now = Instant::now();
        let _ = us(now);
        let (tx, rx) = sync_channel::<(PathBuf, Vec<u8>)>(5);
        let worker = thread::spawn(move || {
            while let Ok((path, bytes)) = rx.recv() {
                if let Err(e) = File::create_new(&path).and_then(|mut f| f.write_all(&bytes)) {
                    let _ = fs::write(path.with_extension("error"), e.to_string());
                }
            }
        });
        Self {
            root: std::env::current_dir().unwrap().join("logs"),
            poll: now,
            request: String::new(),
            run: None,
            tx: Some(tx),
            worker: Some(worker),
        }
    }

    pub fn stop(&mut self) {
        self.run = None;
    }

    pub fn record(
        &mut self,
        scene: &str,
        fresh: bool,
        pixels: &[u8],
        row: impl FnOnce() -> serde_json::Value,
    ) {
        let now = Instant::now();
        if now >= self.poll {
            self.poll = now + Duration::from_millis(200);
            let text = fs::read_to_string(self.root.join("arm")).unwrap_or_default();
            if self.request != text.trim() {
                self.stop();
                self.request = text.trim().to_owned();
            }
        }
        let Some((id, target)) = self.request.split_once(' ') else {
            return;
        };
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return;
        }
        let dir = self.root.join(id);
        if self.run.is_none() {
            // A completed or interrupted run cannot be reopened by an old request.
            if !fresh || scene != target || fs::create_dir(&dir).is_err() {
                return;
            }
            let Ok(log) = File::create_new(dir.join("events.jsonl")) else {
                return;
            };
            self.run = Some(Run {
                log,
                start: now,
                last: now,
                seq: 0,
                bytes: 0,
            });
        }
        let run = self.run.as_mut().unwrap();
        if now.duration_since(run.start) >= Duration::from_secs(55)
            || now.duration_since(run.last) >= Duration::from_secs(3)
            || (fresh && run.bytes + pixels.len() as u64 > 12_000_000_000)
        {
            self.stop();
            return;
        }
        if scene == target {
            run.last = now;
        }
        let mut event = row();
        if fresh {
            run.seq += 1;
            let name = format!("{:05}.bgra", run.seq);
            if self
                .tx
                .as_ref()
                .unwrap()
                .try_send((dir.join(&name), pixels.to_vec()))
                .is_ok()
            {
                run.bytes += pixels.len() as u64;
                event["file"] = name.into();
            } else {
                event["dropped"] = true.into();
            }
        }
        if let Err(e) = writeln!(run.log, "{event}") {
            let _ = fs::write(dir.join("events.error"), e.to_string());
            self.stop();
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.stop();
        drop(self.tx.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
