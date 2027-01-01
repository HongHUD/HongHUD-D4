//! Optional product statistics. No raw status, guide, diagnostics or local
//! identifiers are serializable through this interface.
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
}

fn parse_notice(raw: &str, version: &str) -> Option<Notice> {
    let data: Notice = serde_json::from_str(raw).ok()?;
    if !stable_release(version) {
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

#[derive(Default)]
struct Counts(BTreeMap<&'static str, u32>);

impl Counts {
    fn add(&mut self, key: &'static str, n: u32) {
        if n == 0 {
            return;
        }
        // The receiver rejects the whole batch if any one count is over
        // its per-report limit. Cap each field and reject unknown names here.
        let limit = match key {
            "sessions" => 1,
            "overlay_error" | "update_ok" | "update_failed" => 100,
            "d2core_ok" | "d2core_failed" | "maxroll_ok" | "maxroll_failed" | "d4builds_ok"
            | "d4builds_failed" | "mobalytics_ok" | "mobalytics_failed" | "infinity_ok"
            | "infinity_failed" => 500,
            "fresh" | "unchanged" | "invalid" | "capture_error" => 1_000_000,
            "ocr_fast" | "ocr_medium" | "ocr_slow" | "ocr_error" => 100_000,
            _ => return,
        };
        let value = self.0.entry(key).or_default();
        *value = value.saturating_add(n).min(limit);
    }

    fn encode(&self, version: &str, channel: &str) -> Option<Vec<u8>> {
        if self.0.is_empty() {
            return None;
        }
        serde_json::to_vec(&serde_json::json!({
            "schema": 1, "version": version, "channel": channel, "counts": self.0,
        }))
        .ok()
    }
}

pub(crate) struct Reporter {
    settings: PathBuf,
    epoch: Arc<AtomicU64>,
    since: Instant,
    last_batch: Instant,
    last: Option<(InstanceId, Quality)>,
    counts: Counts,
    update_pending: bool,
    sending: Option<mpsc::Receiver<()>>,
}

impl Reporter {
    pub(crate) fn new(home: &Path, sharing: Sharing) -> Self {
        let mut this = Self {
            settings: home.join(SETTINGS_FILE),
            epoch: Arc::default(),
            since: Instant::now(),
            last_batch: Instant::now(),
            last: None,
            counts: Counts::default(),
            update_pending: false,
            sending: None,
        };
        this.configure(sharing);
        this
    }

    pub(crate) fn configure(&mut self, sharing: Sharing) {
        let epoch = match sharing {
            Sharing::Accepted(epoch) if notice().is_some() => epoch,
            _ => 0,
        };
        self.switch(epoch);
    }

    fn switch(&mut self, epoch: u64) {
        if self.epoch.swap(epoch, Ordering::AcqRel) == epoch {
            return;
        }
        self.last = None;
        self.update_pending = false;
        self.since = Instant::now();
        self.last_batch = self.since;
        self.counts.0.clear();
        if epoch != 0 {
            self.counts.add("sessions", 1);
        }
    }

    pub(crate) fn import(&mut self, label: &str, started: Instant, success: bool) {
        if self.inactive() || started < self.since {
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
        self.counts.add(if success { ok } else { failed }, 1);
    }

    pub(crate) fn overlay_error(&mut self) {
        if !self.inactive() {
            self.counts.add("overlay_error", 1);
        }
    }

    pub(crate) fn begin_update(&mut self) {
        self.update_pending = !self.inactive();
    }

    pub(crate) fn update(&mut self, state: &str, offline: bool) {
        // An automatic update check can start before the first consent
        // dialog. Count a terminal reply only within its original grant.
        if !self.update_pending || state == "progress" {
            return;
        }
        self.update_pending = false;
        // A local rollback is not a network update check or download.
        if offline { return; }
        match state {
            "current" | "available" => self.counts.add("update_ok", 1),
            "error" => self.counts.add("update_failed", 1),
            _ => {}
        }
    }

    pub(crate) fn observe(&mut self, instance: InstanceId, sample: Quality) {
        if self.inactive() || self.epoch.load(Ordering::Acquire) != sample.epoch {
            return;
        }
        let old = self
            .last
            .filter(|(i, _)| *i == instance)
            .map(|(_, s)| s)
            .unwrap_or_default();
        // A single latest snapshot can be polled repeatedly. Accumulate deltas
        // only after the desktop has checked its owner, revision and variant.
        macro_rules! add {
            ($($key:ident),*) => {
                if $(sample.$key < old.$key)||* { return; }
                $(self.counts.add(stringify!($key), sample.$key - old.$key);)*
            }
        }
        add!(
            fresh,
            unchanged,
            invalid,
            capture_error,
            ocr_fast,
            ocr_medium,
            ocr_slow,
            ocr_error
        );
        self.last = Some((instance, sample));
    }

    fn inactive(&self) -> bool {
        self.epoch.load(Ordering::Relaxed) == 0
    }

    pub(crate) fn poll(&mut self) {
        if self.inactive() || self.last_batch.elapsed() < INTERVAL {
            return;
        }
        self.submit();
        self.last_batch = Instant::now();
    }

    pub(crate) fn finish(&mut self, shutdown_started: Instant) {
        if let Some(done) = self.sending.take() {
            // Stopping the overlay and flushing logs share the original
            // deadline. Never wait another full window or retry on exit.
            let remaining = Duration::from_millis(600).saturating_sub(shutdown_started.elapsed());
            let _ = done.recv_timeout(remaining);
        }
        self.switch(0);
    }

    pub(crate) fn submit(&mut self) {
        if self.inactive()
            || self
                .sending
                .as_ref()
                .is_some_and(|r| matches!(r.try_recv(), Err(mpsc::TryRecvError::Empty)))
        {
            return;
        }
        let Some(service) = notice() else { return };
        let Some(body) = self.counts.encode(VERSION, &service.channel) else {
            return;
        };
        self.counts.0.clear();
        let epoch = self.epoch.clone();
        let active = epoch.load(Ordering::Acquire);
        let path = self.settings.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        // Best effort. A timed-out POST may already have been counted. No
        // retry, disk spool or automatic send after a later opt-in.
        let worker = std::thread::Builder::new()
            .name("quality-report".into())
            .spawn(move || {
                let _ = transport::send(service, &body, || {
                    active != 0
                        && epoch.load(Ordering::Acquire) == active
                        && Settings::read(&path)
                            .is_ok_and(|s| s.sharing == Sharing::Accepted(active))
                        && epoch.load(Ordering::Acquire) == active
                });
                let _ = tx.send(());
            });
        if worker.is_ok() {
            self.sending = Some(rx);
        }
    }
}

impl Drop for Reporter {
    fn drop(&mut self) {
        self.epoch.store(0, Ordering::Release);
    }
}
