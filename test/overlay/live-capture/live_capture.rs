//! Diagnostic overlay copy only. Never linked by either product crate.
use crate::{
    capture::{CaptureStatus, ScreenCapturer, WindowTarget},
    desktop_session::OverlayState,
};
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

struct CaptureLog {
    dir: PathBuf,
    file: File,
    start: Instant,
    seq: u32,
}

// @capture has its own log, with no pixels, guide, character, or input data.
// A tick is finished on all three paths: paused, cancelled and normal.
#[derive(Default)]
pub struct Tick {
    start: u64,
    window: Option<WindowTarget>,
    requested: bool,
    enabled: bool,
    pub capture: Option<CaptureStatus>,
    pub fresh: bool,
    pub usable: bool,
    pub guidance: bool,
    pub submitted: Option<(bool, u64)>,
    pub cancelled: bool,
    // Frame-only trace fields. The event-only @capture log must ignore these.
    pub began: u64,
    pub wake: bool,
    pub details: bool,
    pub grabbed: u64,
    pub detected: u64,
    pub revoked: bool,
    pub alt: Option<bool>,
    pub compare_y: Option<bool>,
    pub choice: Option<crate::affix::SlotChoice>,
}

pub struct Probe {
    root: PathBuf,
    poll: Instant,
    request: String,
    run: Option<Run>,
    capture: Option<CaptureLog>,
    surface: u64,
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
            capture: None,
            surface: 0,
            tx: Some(tx),
            worker: Some(worker),
        }
    }

    // Raw recordings must contain complete original clients throughout.
    // The telemetry-only request still exercises the production readback plan.
    pub fn recording_pixels(&self) -> bool {
        self.request.split_once(' ').is_some_and(|(_, target)| target != "@capture")
    }

    pub fn stop_frames(&mut self) {
        self.run = None;
    }

    pub fn begin(
        &mut self,
        window: Option<WindowTarget>,
        changed: bool,
        requested: bool,
        enabled: bool,
    ) -> Tick {
        let now = Instant::now();
        self.surface += u64::from(changed);
        if now >= self.poll {
            self.poll = now + Duration::from_millis(200);
            let text = fs::read_to_string(self.root.join("arm")).unwrap_or_default();
            if self.request != text.trim() {
                self.stop_frames();
                self.request = text.trim().to_owned();
                self.capture = self.request.strip_suffix(" @capture").and_then(|id| {
                    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
                        return None;
                    }
                    let dir = self.root.join(id);
                    fs::create_dir(&dir).ok()?;
                    let file = File::create_new(dir.join("capture.jsonl")).ok()?;
                    Some(CaptureLog {
                        dir,
                        file,
                        start: now,
                        seq: 0,
                    })
                });
            }
        }
        Tick {
            start: us(now),
            window,
            requested,
            enabled,
            ..Tick::default()
        }
    }

    pub fn finish(
        &mut self,
        tick: Tick,
        capturer: &ScreenCapturer,
        shown: bool,
        state: Option<OverlayState>,
    ) {
        let Some(log) = &mut self.capture else {
            return;
        };
        let now = Instant::now();
        if now.duration_since(log.start) >= Duration::from_secs(55) {
            self.capture = None;
            return;
        }
        log.seq += 1;
        let event = serde_json::json!({
            "seq":log.seq, "start":tick.start, "end":us(now), "surface":self.surface,
            "client":tick.window.map(|w| [w.left, w.top, w.width as i32, w.height as i32]),
            "requested":tick.requested, "enabled":tick.enabled, "wgc":capturer.trace_attached(),
            "capture":tick.capture.map(|s| format!("{s:?}")), "fresh":tick.fresh, "usable":tick.usable,
            "source":if tick.fresh {capturer.trace_source_time().map(us)} else {None},
            "guidance":tick.guidance, "submitted":tick.submitted, "cancelled":tick.cancelled,
            "shown":shown, "state":state,
        });
        // Serialize in memory so one observed tick costs one small write.
        let mut line = event.to_string();
        line.push('\n');
        if let Err(e) = log.file.write_all(line.as_bytes()) {
            let _ = fs::write(log.dir.join("capture.error"), e.to_string());
            self.capture = None;
        }
    }

    pub fn record(
        &mut self,
        scene: &str,
        fresh: bool,
        pixels: &[u8],
        row: impl FnOnce() -> serde_json::Value,
    ) {
        let now = Instant::now();
        let Some((id, target)) = self.request.split_once(' ') else {
            return;
        };
        if target == "@capture" || id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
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
            self.stop_frames();
            return;
        }
        if scene == target {
            run.last = now;
        }
        let mut event = row();
        if fresh && pixels.is_empty() {
            self.stop_frames();
            return;
        }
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
            self.stop_frames();
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.stop_frames();
        drop(self.tx.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
