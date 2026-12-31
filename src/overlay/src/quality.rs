//! Opted-in counters passed to the owning desktop. No networking or file I/O.
use crate::{capture::CaptureStatus, diagnostics_settings::Sharing, session::Quality};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
use std::time::{Duration, Instant};

static EPOCH: AtomicU64 = AtomicU64::new(0);
static TOTALS: Mutex<Option<Quality>> = Mutex::new(None);

pub(super) fn set_sharing(choice: Sharing) {
    let epoch = match choice {
        Sharing::Accepted(n) => n,
        _ => 0,
    };
    if EPOCH.load(Ordering::Acquire) == epoch {
        return;
    }
    if let Ok(mut totals) = TOTALS.lock() {
        *totals = (epoch != 0).then_some(Quality {
            epoch,
            ..Default::default()
        });
        EPOCH.store(epoch, Ordering::Release);
    }
}

fn count(epoch: u64, field: impl FnOnce(&mut Quality) -> &mut u32) {
    if epoch == 0 {
        return;
    }
    // If a publisher is copying counters, skip the sample rather than block capture.
    let Ok(mut data) = TOTALS.try_lock() else {
        return;
    };
    if let Some(totals) = data.as_mut().filter(|s| s.epoch == epoch) {
        let n = field(totals);
        *n = n.saturating_add(1);
    }
}

pub(super) fn capture(status: CaptureStatus) {
    count(EPOCH.load(Ordering::Acquire), |s| match status {
        CaptureStatus::NewFrame => &mut s.fresh,
        CaptureStatus::Unchanged => &mut s.unchanged,
        CaptureStatus::InvalidFrame => &mut s.invalid,
        CaptureStatus::Error => &mut s.capture_error,
    });
}

pub(super) struct Measurement(u64, Instant);

pub(super) fn begin_ocr() -> Option<Measurement> {
    let epoch = EPOCH.load(Ordering::Acquire);
    (epoch != 0).then(|| Measurement(epoch, Instant::now()))
}

impl Measurement {
    pub(super) fn finish(self, ok: bool) {
        count(self.0, |s| match self.1.elapsed().as_millis() {
            _ if !ok => &mut s.ocr_error,
            0..50 => &mut s.ocr_fast,
            50..150 => &mut s.ocr_medium,
            _ => &mut s.ocr_slow,
        });
    }
}

#[derive(Default)]
pub(super) struct Publication {
    latest: Option<Quality>,
    updated: Option<Instant>,
}

impl Publication {
    // Status normally writes only on a change. Never turn it into a per-frame log.
    pub(super) fn current(&mut self) -> Option<Quality> {
        let epoch = EPOCH.load(Ordering::Acquire);
        if epoch == 0 {
            self.latest = None;
            return None;
        }
        if self.latest.is_none_or(|s| s.epoch != epoch)
            || self
                .updated
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(60))
        {
            self.latest = TOTALS
                .try_lock()
                .ok()
                .and_then(|v| *v)
                .filter(|s| s.epoch == epoch);
            self.updated = Some(Instant::now());
        }
        self.latest
    }
}
