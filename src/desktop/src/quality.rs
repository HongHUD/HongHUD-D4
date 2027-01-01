//! Optional product statistics. No raw status, guide, diagnostics or local
//! identifiers are serializable through this interface.
mod activity;
#[cfg(test)]
mod tests;
mod transport;

use crate::{
    diagnostics_settings::{stable_release, Settings, Sharing, QUALITY_NOTICE, SETTINGS_FILE},
    session::{InstanceId, Quality},
    update::VERSION,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, OnceLock,
    },
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(3600);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Notice {
    host: String,
    recipient: String,
    region: String,
    pub(crate) privacy: String,
    revision: String,
    channel: String,
    schema: u8,
}

fn parse_notice(raw: &str, version: &str) -> Option<Notice> {
    // Schema 1 notices did not describe operational metrics. Fail closed on old builds.
    let data: Notice = serde_json::from_str(raw).ok()?;
    if data.schema != 2 || !stable_release(version) {
        return None;
    }
    let privacy = url::Url::parse(&data.privacy).ok()?;
    if !data.privacy.starts_with("https://")
        || data
            .privacy
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        || privacy.scheme() != "https"
        || !privacy.username().is_empty()
        || privacy.password().is_some()
        || privacy.host_str().is_none()
        || privacy.query().is_some()
        || data.privacy.len() > 256
        || !matches!(data.channel.as_str(), "portable" | "store")
        || data.host.len() > 253
        || !data.host.contains('.')
        || !data.host.split('.').all(|s| {
            (1..=63).contains(&s.len())
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        || !matches!(url::Host::parse(&data.host), Ok(url::Host::Domain(_)))
    {
        return None;
    }
    for text in [&data.recipient, &data.region, &data.revision] {
        if text.trim().is_empty() || text.chars().any(char::is_control) || text.len() > 192 {
            return None;
        }
    }
    Some(data)
}

pub(crate) fn notice() -> Option<&'static Notice> {
    static NOTICE: OnceLock<Option<Notice>> = OnceLock::new();
    NOTICE
        .get_or_init(|| parse_notice(QUALITY_NOTICE?, option_env!("HONGHUD_VERSION")?))
        .as_ref()
}

const MAX_BODY: usize = 4096;
const START_DELAY: Duration = Duration::from_secs(45);

fn limits() -> &'static BTreeMap<&'static str, u32> {
    static LIMITS: OnceLock<BTreeMap<&str, u32>> = OnceLock::new();
    LIMITS.get_or_init(|| {
        serde_json::from_str(include_str!("../../shared/diagnostics/metrics.json"))
            .expect("checked product metric registry")
    })
}

#[derive(Default)]
struct Counts(BTreeMap<&'static str, u32>);

impl Counts {
    fn add(&mut self, key: &str, n: u32) {
        if n == 0 {
            return;
        }
        // Resolve even generated gap buckets against the same closed registry as the Worker.
        let Some((&key, &limit)) = limits().get_key_value(key) else {
            return;
        };
        let value = self.0.entry(key).or_default();
        let total = value.saturating_add(n);
        *value = total.min(limit);
        if total > limit {
            self.0.insert("truncated", 1);
        }
    }

    fn encode(&self, version: &str, channel: &str, day: u64) -> Option<Vec<u8>> {
        if self.0.is_empty() {
            return None;
        }
        serde_json::to_vec(&serde_json::json!({
            "schema": 2, "version": version, "channel": channel, "day":day, "counts": self.0,
        }))
        .ok()
        .filter(|body| body.len() <= MAX_BODY)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ImportOutcome {
    Read,
    Timeout,
    View,
    Data,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    #[default]
    Browse,
    Guide,
    Game,
    Shown,
}

struct Receipt {
    epoch: u64,
    day: Option<u64>,
    status: Option<u32>,
}

pub(crate) struct Reporter {
    settings: PathBuf,
    epoch: Arc<AtomicU64>,
    since: Instant,
    last_batch: Instant,
    first_batch: bool,
    last_tick: Instant,
    running: Duration,
    sent_seconds: u64,
    active: bool,
    day: u64,
    stage: Stage,
    journal: activity::Activity,
    last: Option<(InstanceId, Quality)>,
    counts: Counts,
    // None: not tracked, false: manifest check, true: installation request.
    update_pending: Option<bool>,
    sending: Option<mpsc::Receiver<Receipt>>,
}

impl Reporter {
    pub(crate) fn new(home: &Path) -> Self {
        let now = Instant::now();
        Self {
            settings: home.join(SETTINGS_FILE),
            epoch: Arc::default(),
            since: now,
            last_batch: now,
            first_batch: true,
            last_tick: now,
            running: Duration::ZERO,
            sent_seconds: 0,
            active: false,
            day: 0,
            stage: Stage::Browse,
            journal: activity::Activity::default(),
            last: None,
            counts: Counts::default(),
            update_pending: None,
            sending: None,
        }
    }

    pub(crate) fn configure(&mut self, sharing: Sharing) {
        let epoch = match sharing {
            Sharing::Enabled(epoch) if notice().is_some() => epoch,
            _ => 0,
        };
        let changed = self.switch(epoch);
        if changed && epoch != 0 {
            self.journal = activity::Activity::start(&self.settings, epoch, &mut self.counts);
        } else if sharing == Sharing::Declined {
            activity::Activity::clear(&self.settings);
        }
    }

    fn switch(&mut self, epoch: u64) -> bool {
        if self.epoch.swap(epoch, Ordering::AcqRel) == epoch {
            return false;
        }
        self.last = None;
        // Discard any receipt from a previous opt-in. Its worker rechecks the epoch before POST.
        self.sending = None;
        self.update_pending = None;
        self.since = Instant::now();
        self.last_tick = self.since;
        self.last_batch = self.since;
        self.first_batch = true;
        self.running = Duration::ZERO;
        self.sent_seconds = 0;
        self.active = epoch != 0;
        self.day = activity::today();
        self.stage = Stage::Browse;
        self.journal = activity::Activity::default();
        self.counts.0.clear();
        if epoch != 0 {
            self.counts.add("sessions", 1);
        }
        true
    }

    fn rollover(&mut self) {
        let today = activity::today();
        if self.day == today || self.inactive() {
            return;
        }
        // Seal the old UTC day before accepting new activity. Discard an old
        // in-memory tail after a long sleep rather than assigning it to today.
        if self.day + 1 == today
            && crate::diagnostics_settings::unix_ms() % 86_400_000 < 300_000
            && !self.pending()
        {
            self.submit();
        }
        if self.inactive() {
            return;
        }
        if !self.counts.0.is_empty() {
            self.counts.0.clear();
            self.counts.add("discarded_day", 1);
        }
        self.sent_seconds = self.running.as_secs();
        self.active = false;
        self.day = today;
        self.first_batch = true;
        self.last_batch = Instant::now();
    }

    fn ready_for_event(&mut self) -> bool {
        if self.inactive() {
            return false;
        }
        self.rollover();
        !self.inactive()
    }

    pub(crate) fn action(&mut self, key: &'static str) {
        if !self.ready_for_event() {
            return;
        }
        self.active = true;
        self.counts.add(key, 1);
    }

    pub(crate) fn guide(&mut self, guide: &serde_json::Value, restored: bool) {
        if !self.ready_for_event() {
            return;
        }
        self.stage = self.stage.max(Stage::Guide);
        self.active = true;
        self.counts.add(
            if restored {
                "guide_restore"
            } else {
                "guide_activate"
            },
            1,
        );
        // The selected guide's class is not the identity of a live character.
        self.counts.add(
            match guide["class"].as_str().unwrap_or_default() {
                "Barbarian" => "class_barbarian",
                "Druid" => "class_druid",
                "Necromancer" => "class_necromancer",
                "Rogue" => "class_rogue",
                "Sorcerer" => "class_sorcerer",
                "Spiritborn" => "class_spiritborn",
                "Paladin" => "class_paladin",
                "Warlock" => "class_warlock",
                _ => "class_unknown",
            },
            1,
        );
    }

    pub(crate) fn includes(&self, started: Instant) -> bool {
        !self.inactive() && started >= self.since
    }

    pub(crate) fn import(&mut self, label: &str, started: Instant, outcome: ImportOutcome) {
        if !self.includes(started) || !self.ready_for_event() {
            return;
        }
        let (ok, failed) = match label {
            "暗黑核" => ("d2core_ok", "d2core_failed"),
            "Maxroll" => ("maxroll_ok", "maxroll_failed"),
            "D4Builds" => ("d4builds_ok", "d4builds_failed"),
            "Mobalytics" => ("mobalytics_ok", "mobalytics_failed"),
            "InfinityBuilds" => ("infinity_ok", "infinity_failed"),
            _ => return,
        };
        self.active = true;
        if matches!(outcome, ImportOutcome::Read) {
            self.counts.add(ok, 1);
            self.counts.add(
                match started.elapsed().as_secs() {
                    0..2 => "import_lt2",
                    2..10 => "import_2_10",
                    _ => "import_10_plus",
                },
                1,
            );
        } else {
            self.counts.add(failed, 1);
            self.counts.add(
                match outcome {
                    ImportOutcome::Timeout => "import_timeout",
                    ImportOutcome::View => "import_view",
                    _ => "import_data",
                },
                1,
            );
        }
    }

    pub(crate) fn overlay_error(&mut self, start: bool) {
        if self.ready_for_event() {
            self.counts.add("overlay_error", 1);
            self.counts.add(
                if start {
                    "overlay_start_error"
                } else {
                    "overlay_exit_error"
                },
                1,
            );
        }
    }

    pub(crate) fn begin_update(&mut self, install: bool) {
        self.update_pending = (!self.inactive()).then_some(install);
        if install {
            self.action("update_install");
        }
    }

    pub(crate) fn update(&mut self, status: &serde_json::Value) {
        if !self.ready_for_event() {
            return;
        }
        let Some(install) = self.update_pending else {
            return;
        };
        let state = status["state"].as_str().unwrap_or("error");
        if state == "progress" {
            if status["message"] == "retry" {
                self.counts.add("update_retry", 1);
                if status["switching"] == true {
                    self.counts.add("update_mirror", 1);
                }
            }
            return;
        }
        self.update_pending = None;
        if status["offline"] == true {
            return;
        }
        match state {
            "current" | "available" if !install => {
                self.counts.add("update_ok", 1);
                if state == "available" {
                    self.counts.add("update_available", 1);
                }
            }
            "restart" if install => self.counts.add("update_ready", 1),
            "error" => {
                self.counts.add("update_failed", 1);
                self.counts.add(
                    if install {
                        "update_install_error"
                    } else {
                        "update_check_error"
                    },
                    1,
                );
                self.counts.add(
                    match status["code"].as_str().unwrap_or_default() {
                        "network" | "tls" => "fail_network",
                        "timeout" => "fail_timeout",
                        "limited" => "fail_limited",
                        "http" | "missing" | "response" => "fail_http",
                        "signature" | "checksum" | "package" => "fail_integrity",
                        "write" | "backup" | "locked" | "busy" => "fail_storage",
                        _ => "fail_other",
                    },
                    1,
                );
            }
            _ => {}
        }
    }

    pub(crate) fn observe(&mut self, instance: InstanceId, sample: Quality) {
        if !self.ready_for_event() || self.epoch.load(Ordering::Acquire) != sample.epoch {
            return;
        }
        let old = self
            .last
            .filter(|(i, _)| *i == instance)
            .map(|(_, s)| s)
            .unwrap_or_default();
        // A snapshot may be polled many times. Reject any rollback as a whole.
        macro_rules! add {
            ($($key:ident),*) => {
                if $(sample.$key < old.$key)||* { return; }
                $(self.counts.add(stringify!($key), sample.$key - old.$key);)*
                if $(stringify!($key).starts_with("show_") && sample.$key > old.$key)||* {
                    self.active = true;
                    self.stage = Stage::Shown;
                }
            }
        }
        add!(
            fresh,
            unchanged,
            invalid,
            capture_error,
            grab_lt4,
            grab_4_16,
            grab_16_33,
            grab_33_plus,
            ocr_fast,
            ocr_medium,
            ocr_slow,
            ocr_error,
            height_1080,
            height_1440,
            height_2160,
            input_keyboard,
            input_controller,
            input_unknown,
            input_outside,
            foreground_seconds,
            shown_seconds,
            gear_hit,
            gear_miss,
            gear_no_target,
            gear_unknown,
            gear_reading,
            aspect_standard,
            aspect_other,
            aspect_wide,
            show_gear,
            show_skills,
            show_paragon,
            show_warplan,
            show_mercenary,
            show_temper,
            show_mechanic,
            show_talisman,
            show_hellwyrm,
            render_failed,
            cpu_lt5,
            cpu_5_20,
            cpu_20_50,
            cpu_50_plus,
            mem_lt128,
            mem_128_256,
            mem_256_512,
            mem_512_plus,
            gpu_lt128,
            gpu_128_256,
            gpu_256_512,
            gpu_512_plus
        );
        if sample.foreground_seconds > old.foreground_seconds {
            self.stage = self.stage.max(Stage::Game);
            self.active = true;
        }
        self.last = Some((instance, sample));
    }

    fn inactive(&self) -> bool {
        self.epoch.load(Ordering::Relaxed) == 0
    }

    fn tick(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last_tick);
        self.last_tick = now;
        // Exclude suspend and long stalls. This measures app runtime, not play time.
        if elapsed <= Duration::from_secs(5) {
            self.running += elapsed;
        }
    }

    fn receive(&mut self, result: Receipt) {
        if self.inactive() || result.epoch != self.epoch.load(Ordering::Acquire) {
            return;
        }
        if let Some(day) = result.day {
            match result.status {
                Some(204) => self.journal.confirm(day),
                Some(400..=499) => {
                    self.journal.rejected(day);
                    if day == self.day {
                        self.active = true;
                    }
                }
                _ => {}
            }
        }
        self.counts.add(
            match result.status {
                Some(204) => "delivery_ok",
                Some(429) => "delivery_limited",
                Some(400..=499) => "delivery_rejected",
                Some(_) => "delivery_unavailable",
                None => "delivery_network",
            },
            1,
        );
    }

    fn pending(&mut self) -> bool {
        if let Some(rx) = self.sending.take() {
            match rx.try_recv() {
                Ok(r) => self.receive(r),
                Err(mpsc::TryRecvError::Empty) => {
                    self.sending = Some(rx);
                    return true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {}
            }
        }
        false
    }

    pub(crate) fn poll(&mut self) {
        if self.inactive() {
            return;
        }
        self.tick(Instant::now());
        self.rollover();
        if self.inactive() {
            return;
        }
        let jitter = self.epoch.load(Ordering::Relaxed) % 31;
        let interval = if self.first_batch {
            START_DELAY + Duration::from_secs(jitter)
        } else {
            INTERVAL + Duration::from_secs(jitter * 4)
        };
        if !self.pending() && self.last_batch.elapsed() >= interval {
            self.submit();
        }
    }

    fn ending(&mut self) {
        self.tick(Instant::now());
        self.counts.add(
            match self.stage {
                Stage::Browse => "end_browse",
                Stage::Guide => "end_guide",
                Stage::Game => "end_game",
                Stage::Shown => "end_shown",
            },
            1,
        );
        let seconds = self.running.as_secs().min(604_800) as u32;
        self.counts.add("closed_seconds", seconds);
        self.counts.add(
            match seconds {
                0..300 => "duration_lt5",
                300..1800 => "duration_5_30",
                1800..7200 => "duration_30_120",
                _ => "duration_120_plus",
            },
            1,
        );
    }

    pub(crate) fn finish(&mut self, shutdown_started: Instant) {
        if !self.ready_for_event() {
            return;
        }
        self.ending();
        // The exit budget is shared with the overlay and the log writer.
        // If a regular POST is already in flight, never queue a retry of it.
        let remaining = || Duration::from_millis(600).saturating_sub(shutdown_started.elapsed());
        if let Some(rx) = self.sending.take() {
            if let Ok(r) = rx.recv_timeout(remaining()) {
                self.receive(r);
            } else {
                self.journal.close();
                self.switch(0);
                return;
            }
        }
        if !remaining().is_zero() {
            self.submit();
        }
        if let Some(rx) = self.sending.take() {
            if let Ok(r) = rx.recv_timeout(remaining()) {
                self.receive(r);
            }
        }
        self.journal.close();
        self.switch(0);
    }

    fn submit(&mut self) {
        if self.inactive() || self.pending() {
            return;
        }
        let Some(service) = notice() else { return };
        let epoch = self.epoch.clone();
        let active = epoch.load(Ordering::Acquire);
        let path = self.settings.clone();
        let current = Settings::read(&path)
            .map(|s| s.sharing)
            .unwrap_or(Sharing::Inactive);
        if current != Sharing::Enabled(active) {
            self.configure(if current == Sharing::Declined {
                current
            } else {
                Sharing::Inactive
            });
            return;
        }
        let day = self.day;
        let stamp = self.active && self.journal.reserve(day, &mut self.counts);
        self.active = false;
        let seconds = self.running.as_secs();
        self.counts.add(
            "runtime_seconds",
            seconds
                .saturating_sub(self.sent_seconds)
                .min(u32::MAX as u64) as u32,
        );
        self.sent_seconds = seconds;
        self.last_batch = Instant::now();
        self.first_batch = false;
        let Some(body) = self.counts.encode(VERSION, &service.channel, day) else {
            if stamp {
                self.journal.rejected(day);
            }
            self.counts.0.clear();
            return;
        };
        self.counts.0.clear();
        let (tx, rx) = mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("quality-report".into())
            .spawn(move || {
                let status = transport::send(service, &body, || {
                    active != 0
                        && epoch.load(Ordering::Acquire) == active
                        && Settings::read(&path)
                            .is_ok_and(|s| s.sharing == Sharing::Enabled(active))
                        && epoch.load(Ordering::Acquire) == active
                });
                let _ = tx.send(Receipt {
                    epoch: active,
                    day: stamp.then_some(day),
                    status,
                });
            });
        if worker.is_ok() {
            self.sending = Some(rx);
        } else if stamp {
            self.journal.rejected(day);
            self.active = true;
        }
    }
}

impl Drop for Reporter {
    fn drop(&mut self) {
        self.epoch.store(0, Ordering::Release);
    }
}
