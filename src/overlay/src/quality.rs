//! Quality counters passed to the owning desktop. No networking or file I/O.
mod usage;
pub(crate) use usage::Meter;
use crate::{capture::CaptureStatus, diagnostics_settings::Sharing, session::Quality};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
use std::time::{Duration, Instant};

static COUNTERS: Counters = Counters::new();

struct Counters {
    // An odd generation admits samples. This local ticket also changes across
    // a read failure, even if the same settings epoch is later confirmed.
    generation: AtomicU64,
    totals: Mutex<Option<Quality>>,
}

impl Counters {
    const fn new() -> Self {
        Self { generation: AtomicU64::new(0), totals: Mutex::new(None) }
    }

    fn ticket(&self) -> Option<u64> {
        let value = self.generation.load(Ordering::Acquire);
        (value & 1 != 0).then_some(value)
    }

    // None means settings could not be read. Freeze previously enabled
    // totals so the desktop can continue to take monotonic deltas. An actual
    // switch-off, invalid setting or new epoch discards those totals.
    fn configure(&self, choice: Option<Sharing>) {
        let Ok(mut data) = self.totals.lock() else {
            self.generation.store(0, Ordering::Release);
            return;
        };
        let old = self.generation.load(Ordering::Relaxed);
        let active = old & 1 != 0;
        let epoch = match choice {
            Some(Sharing::Enabled(epoch)) if epoch != 0 => epoch,
            _ => {
                if active {
                    self.generation.store(old.wrapping_add(1), Ordering::Release);
                }
                if choice.is_some() {
                    *data = None;
                }
                return;
            }
        };
        if data.is_none_or(|s| s.epoch != epoch) {
            *data = Some(Quality { epoch, ..Default::default() });
        } else if active {
            return;
        }
        self.generation.store(old.wrapping_add(if active { 2 } else { 1 }), Ordering::Release);
    }

    fn add(&self, ticket: u64, update: impl FnOnce(&mut Quality)) {
        // No disk access and no blocking in the capture or OCR threads.
        let Ok(mut data) = self.totals.try_lock() else { return };
        if let Some(totals) = data.as_mut().filter(|_| self.ticket() == Some(ticket)) {
            update(totals);
        }
    }

    fn count(&self, ticket: u64, field: impl FnOnce(&mut Quality) -> &mut u32) {
        self.add(ticket, |totals| increment(field(totals)));
    }
}

fn increment(n: &mut u32) {
    *n = n.saturating_add(1);
}

pub(super) fn set_sharing(choice: Sharing) {
    COUNTERS.configure(Some(choice));
}

pub(super) fn pause() {
    COUNTERS.configure(None);
}

pub(super) fn begin_grab() -> Option<Measurement> {
    Some(Measurement(COUNTERS.ticket()?, Instant::now()))
}

impl Measurement {
    pub(super) fn captured(self, status: CaptureStatus) {
        let ms = self.1.elapsed().as_millis();
        COUNTERS.add(self.0, |s| {
            increment(match status {
                CaptureStatus::NewFrame => &mut s.fresh,
                CaptureStatus::Unchanged => &mut s.unchanged,
                CaptureStatus::InvalidFrame => &mut s.invalid,
                CaptureStatus::Error => &mut s.capture_error,
            });
            // Only time polls delivering a new frame. Empty polls would hide slow captures.
            if status == CaptureStatus::NewFrame {
                increment(match ms {
                    0..4 => &mut s.grab_lt4,
                    4..16 => &mut s.grab_4_16,
                    16..33 => &mut s.grab_16_33,
                    _ => &mut s.grab_33_plus,
                });
            }
        });
    }
}

pub(super) struct Measurement(u64, Instant);

pub(super) fn begin_ocr() -> Option<Measurement> {
    Some(Measurement(COUNTERS.ticket()?, Instant::now()))
}

impl Measurement {
    pub(super) fn finish(self, ok: bool) {
        COUNTERS.count(self.0, |s| match self.1.elapsed().as_millis() {
            _ if !ok => &mut s.ocr_error,
            0..50 => &mut s.ocr_fast,
            50..150 => &mut s.ocr_medium,
            _ => &mut s.ocr_slow,
        });
    }
}

#[derive(Default)]
pub(super) struct Publication {
    generation: u64,
    latest: Option<Quality>,
    updated: Option<Instant>,
}

impl Publication {
    pub(super) fn current(&mut self) -> Option<Quality> {
        self.read(&COUNTERS)
    }

    pub(super) fn finish(&mut self) -> Option<Quality> {
        self.updated = None;
        self.read(&COUNTERS)
    }

    // Publish promptly on resume, otherwise at most once a minute.
    fn read(&mut self, counters: &Counters) -> Option<Quality> {
        let Some(ticket) = counters.ticket() else {
            self.latest = None;
            return None;
        };
        if self.generation != ticket || self.latest.is_none()
            || self.updated.is_none_or(|t| t.elapsed() >= Duration::from_secs(60))
        {
            self.latest = counters.totals.try_lock().ok().and_then(|v| *v);
            self.generation = ticket;
            self.updated = Some(Instant::now());
        }
        self.latest.filter(|_| counters.ticket() == Some(ticket))
    }
}

#[test]
fn transient_read_failure_pauses_counts_and_invalidates_in_flight_ocr() {
    let counters = Counters::new();
    let mut publication = Publication::default();
    counters.configure(Some(Sharing::Enabled(7)));
    let before = counters.ticket().unwrap();
    counters.count(before, |s| &mut s.capture_error);
    counters.count(before, |s| &mut s.fresh);
    assert_eq!(publication.read(&counters).unwrap().capture_error, 1);

    counters.configure(None);
    assert!(counters.ticket().is_none());
    assert!(publication.read(&counters).is_none());
    counters.count(before, |s| &mut s.fresh);
    counters.configure(Some(Sharing::Enabled(7)));
    let resumed = counters.ticket().unwrap();
    assert_ne!(resumed, before);
    // An OCR request crossing the unreadable interval must remain invalid.
    counters.count(before, |s| &mut s.ocr_error);
    counters.count(resumed, |s| &mut s.fresh);
    let row = publication.read(&counters).unwrap();
    assert_eq!((row.epoch, row.capture_error, row.fresh, row.ocr_error), (7, 1, 2, 0));
    counters.configure(Some(Sharing::Enabled(7)));
    assert_eq!(counters.ticket(), Some(resumed));
}

#[test]
fn withdrawal_or_a_different_epoch_never_resumes_old_counts() {
    let counters = Counters::new();
    let mut publication = Publication::default();
    for stop in [Sharing::Declined, Sharing::Inactive, Sharing::Enabled(0)] {
        counters.configure(Some(Sharing::Enabled(9)));
        let ticket = counters.ticket().unwrap();
        counters.count(ticket, |s| &mut s.invalid);
        counters.configure(None);
        counters.configure(Some(stop));
        assert!(counters.ticket().is_none());
        assert!(counters.totals.lock().unwrap().is_none());
        counters.configure(Some(Sharing::Enabled(9)));
        counters.count(ticket, |s| &mut s.invalid);
        assert_eq!(publication.read(&counters).unwrap().invalid, 0);
    }
    let ticket = counters.ticket().unwrap();
    counters.count(ticket, |s| &mut s.fresh);
    counters.configure(Some(Sharing::Enabled(10)));
    counters.count(ticket, |s| &mut s.ocr_error);
    let row = publication.read(&counters).unwrap();
    assert_eq!((row.epoch, row.fresh, row.ocr_error), (10, 0, 0));
}
