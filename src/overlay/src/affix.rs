//! Schedule the two item-card tracks, bind them to the current selection, and
//! publish only replies confirmed by the foreground frame.
use crate::capture::CardEvidence;
use crate::affix_card::{BodyEdges, CardLocator};
use crate::build_data::{BuildData, GearAffixes};
use crate::matcher::RectI;
#[cfg(test)]
use crate::native_ocr::OcrWorker;
pub use crate::session::AffixStyle;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

mod attribute_bullet;
mod compare_icon;
mod comparison;
pub(crate) mod gems;
mod gutter;
mod locate;
pub(crate) mod prisms;
mod repeat;
mod rows;
mod rune_item;
mod scan;
mod slot_icon;
mod slot_request;
mod slot_selection;
pub(crate) mod sockets;
mod stamp;
mod talisman_card;
mod tooltip;
mod tracking;
mod traits;
mod view;
mod vocabulary;
mod worker;

use rows::{mark_row, match_core_rows, rune_heading, tooltip_end};
pub(crate) use rune_item::Focus as EquipmentFocus;
use scan::{finish_scan, scan_lines};
use slot_request::SlotCheck;
pub(crate) use slot_request::{single_card_direction, SlotRequest};
use slot_selection::Selection;
use stamp::{content_stamp, TextStamp};
use tooltip::{
    aspect_prefix, match_tooltip, matches_slot, read_item_power, weapon_slot, weapon_type, WeaponSlot,
};
use tracking::{calibrated_fade, BagHover, CachedCard, CardTrack, OpeningCard};
pub use view::{AffixIssue, AffixView, CardStatus, WeaponTypeCheck};
use vocabulary::{affix_name, label, letters, roll_text, AffixVocabulary};

#[cfg(test)]
use self::{
    stamp::text_blocks,
    tooltip::{plain_type, target_choices},
    tracking::{steady_rails, OpeningEdges},
    view::paired_effects,
};

const LOCATE_WHILE_TRACKING: Duration = Duration::from_millis(100);
const MAX_OPENING_WAIT: Duration = Duration::from_millis(85);
const MAX_ATTEMPTS: u8 = 2;

#[derive(Debug)]
struct Line {
    text: String,
    rect: RectI,
    number_x: Option<i32>,
}

enum ScanRequest {
    Prepare,
    #[cfg(feature = "ocr-gpu")]
    ReleaseGpu,
    Read(ScanJob, ScanTarget),
}

// Share the model and cancellation protocol, never the matching rules.
enum ScanTarget {
    Equipment(Option<Vec<OcrLine>>),
    Global,
    Talisman(Arc<crate::talisman::Plan>, usize),
}

struct ScanJob {
    core: Vec<String>,
    card: usize,
    generation: u64,
    crop: RectI,
    height: usize,
    pixels: Vec<u8>,
    targets: Vec<GearAffixes>,
    vocabulary: Arc<AffixVocabulary>,
    timing: Option<ScanDispatch>,
}

struct ScanDispatch {
    scan: u64,
    attempt: u8,
    preview: bool,
    first_seen: Instant,
    hover_started: Option<Instant>,
    queued_at: Instant,
    copy_ms: f64,
}

struct ScanReply {
    fresh: Option<(RectI, Vec<OcrLine>)>,
    card: usize,
    generation: u64,
    outcome: ScanOutcome,
    pixels: Vec<u8>,
    timing: Option<(Instant, serde_json::Value)>,
}

#[derive(Serialize)]
pub(crate) struct AffixFrameTiming {
    pub started_ms: f64,
    pub scan_work_ms: f64,
    pub locate_ms: Option<f64>,
    pub located: Option<[i32; 4]>,
    pub equipped: Option<[i32; 4]>,
    pub candidate_since_ms: Option<f64>,
    pub stable: Option<bool>,
    pub ready: Option<&'static str>,
}

struct ScanResult {
    stamp: TextStamp,
    views: Vec<AffixView>,
    issue: Option<AffixIssue>,
}

type ScanOutcome = Result<Option<ScanResult>, AffixIssue>;

pub struct AffixScanner {
    #[cfg(test)]
    replay_cache: ReplayCache,
    core: Vec<String>,
    request: SyncSender<ScanRequest>,
    prepare_sent: bool,
    #[cfg(feature = "ocr-gpu")]
    gpu_requested: Arc<std::sync::atomic::AtomicBool>,
    response: Receiver<ScanReply>,
    wake: Receiver<()>,
    unavailable: Arc<OnceLock<AffixIssue>>,
    in_flight: Option<(usize, u64)>,
    queued_equipped: Option<u64>,
    generations: Arc<[AtomicU64; 2]>,
    crop_buffer: Vec<u8>,
    vocabulary: Arc<AffixVocabulary>,
    locator: CardLocator,
    wheel_slot: Option<usize>,
    lone_worn: bool,
    comparison: compare_icon::Comparison,
    comparison_focus: Option<slot_selection::ComparisonFocus>,
    pub(crate) opens_right: Option<bool>,
    checked_slot: Option<SlotCheck>,
    pub(crate) body_edges: Option<BodyEdges>,
    focus: rune_item::Focus,
    inventory_y: Option<i32>,
    bag_hover: BagHover,
    next_locate: Instant,
    cards: [CardTrack; 2],
    scans_started: u64,
    trace: bool,
    scan_traces: VecDeque<serde_json::Value>,
    frame_timing: Option<AffixFrameTiming>,
}

// Cumulative per scanner (per independently replayed segment). A hit is
// not a successful delivery, and neither is evidence of a rendered card.
#[cfg(test)]
#[derive(Default, Serialize)]
pub(crate) struct ReplayCache {
    cell_switches: u64,
    reuse_sent: u64,
    reuse_rejected: u64,
    reuse_applied: u64,
    expired_replies: u64,
    applied_replies: u64,
    rejected_replies: u64,
}

/// One immutable selection of the two tracks for the current tick. The borrow
/// prevents any consumer from changing selection midway through publication.
#[derive(Clone, Copy, Default)]
pub(crate) struct CardReadings<'a> {
    pub views: [Option<&'a AffixView>; 2],
    pub status: [CardStatus; 2],
}

impl AffixScanner {
    #[cfg(test)]
    pub(crate) fn card_generations(&self) -> [u64; 2] {
        self.cards.each_ref().map(|t| t.generation)
    }

    #[cfg(test)]
    pub(crate) fn cache_diagnostics(&self) -> &ReplayCache {
        &self.replay_cache
    }

    pub fn new(data_dir: &Path, trace: bool) -> Self {
        // One model owner. A focus scan can wait behind Prepare. Only the
        // stable comparison may queue behind it, on a later fresh frame.
        let (request, jobs) = mpsc::sync_channel::<ScanRequest>(2);
        let (results, response) = mpsc::channel();
        let (signal, wake) = mpsc::sync_channel(1);
        let unavailable = Arc::new(OnceLock::new());
        let generations = Arc::new([AtomicU64::new(0), AtomicU64::new(0)]);
        #[cfg(feature = "ocr-gpu")]
        let gpu_requested = Arc::new(std::sync::atomic::AtomicBool::new(false));
        worker::Worker {
            #[cfg(feature = "ocr-gpu")]
            gpu_requested: Arc::clone(&gpu_requested),
            jobs,
            results,
            signal,
            unavailable: Arc::clone(&unavailable),
            generations: Arc::clone(&generations),
        }
        .spawn(data_dir, trace);
        Self {
            #[cfg(test)]
            replay_cache: Default::default(),
            request,
            prepare_sent: false,
            #[cfg(feature = "ocr-gpu")]
            gpu_requested,
            core: Vec::new(),
            response,
            wake,
            unavailable,
            in_flight: None,
            queued_equipped: None,
            generations,
            crop_buffer: Vec::new(),
            vocabulary: Arc::default(),
            locator: CardLocator::default(),
            wheel_slot: None,
            lone_worn: false,
            comparison: Default::default(),
            comparison_focus: None,
            opens_right: None,
            checked_slot: None,
            body_edges: None,
            focus: rune_item::Focus::Equipment,
            inventory_y: None,
            bag_hover: BagHover::default(),
            next_locate: Instant::now(),
            cards: Default::default(),
            scans_started: 0,
            trace,
            scan_traces: VecDeque::new(),
            frame_timing: None,
        }
    }

    /// Core preferences can change without replacing the shared build snapshot.
    pub(crate) fn core_affixes(&self) -> &[String] {
        &self.core
    }

    /// The desktop may publish the same selection under a new transport revision.
    /// Keep the vocabulary, socket targets, hover history and pending reads together.
    pub(crate) fn apply_selection(
        &mut self, build: &BuildData, variant: usize, core: Vec<String>, context_changed: bool,
    ) -> bool {
        if !context_changed && self.core == core {
            return false;
        }
        self.set_build(build, core);
        self.select_sockets(build, variant);
        true
    }

    pub fn set_build(&mut self, build: &BuildData, core: Vec<String>) {
        // Core terms affect OCR matching on both sides, even within the same
        // build and variant. Style-only updates must leave the cards intact.
        if self.core != core { self.clear(); }
        self.bag_hover.repeats = repeat::History::default();
        self.vocabulary = Arc::new(AffixVocabulary::new(
            build.affix_vocabulary.iter()
                .chain(build.variants.iter().flat_map(|variant| &variant.gear_affixes).flat_map(|gear| &gear.labels))
                .chain(&core)
                .map(String::as_str),
        ));
        self.core = core;
    }

    pub fn issue(&self) -> Option<AffixIssue> {
        self.unavailable.get().copied().or(self.cards[0].issue)
    }

    pub fn views(&self) -> [Option<&AffixView>; 2] {
        if !matches!(self.cards[0].selected, Selection::View(_)) { return [None, None]; }
        let hovered = self.cards[0].active();
        let equipped = &self.cards[1];
        let same_slot = hovered.and_then(|h| {
            if !matches!(equipped.selected, Selection::View(_)) { return None; }
            let mut matches = equipped.views.iter().filter(|v| v.target_index == h.target_index);
            let view = matches.next()?;
            matches.next().is_none().then_some(view)
        });
        [hovered, if hovered.is_some() { same_slot } else { equipped.active() }]
    }

    /// Focused card and equipped comparison, using the same Alt selection as the marks.
    #[cfg(test)]
    pub fn card_status(&self) -> [CardStatus; 2] {
        self.readings().status
    }

    pub(crate) fn readings(&self) -> CardReadings<'_> {
        let views = self.views();
        let status = std::array::from_fn(|i| {
            let track = &self.cards[i];
            if track.missed_frames != 0 {
                CardStatus::Absent
            } else if track.selected == Selection::Uncertain {
                CardStatus::Unknown
            } else if track.selected == Selection::Missing {
                CardStatus::NoTarget
            } else if let Some(view) = views[i] {
                view.status()
            } else if let Some(opening) = &track.opening {
                // The final reply can be rejected on stamp mismatch without an issue.
                if opening.attempts < MAX_ATTEMPTS || self.in_flight == Some((i, track.generation)) {
                    CardStatus::Reading
                } else {
                    CardStatus::Unknown
                }
            } else if track.cached.is_none() {
                CardStatus::Absent
            } else if track.issue == Some(AffixIssue::NoTarget) {
                CardStatus::NoTarget
            } else {
                CardStatus::Unknown
            }
        });
        CardReadings { views, status }
    }

    pub fn card_bounds(&self) -> [Option<RectI>; 2] {
        self.cards.each_ref().map(|track| {
            if track.missed_frames != 0 { return None; }
            track.cached.as_ref().map(|card| card.bounds)
                .or_else(|| track.opening.as_ref().map(|card| card.bounds))
        })
    }

    // A comparison already gives the direction. Only a recognized, current
    // single item can own the optional search on the next captured frame.
    pub(crate) fn slot_request(&self, input: crate::scene::PanelInput, height: usize) -> Option<SlotRequest> {
        let target = self.views()[0]?.target_index;
        let bounds = self.card_bounds();
        let request = SlotRequest::new(self.cards[0].generation, target, input, bounds)?;
        let anchor = self.body_edges.zip(bounds[0]);
        request.needs_probe(self.checked_slot, height, anchor).then_some(request)
    }

    pub(crate) fn accept_slot(&mut self, request: SlotRequest, input: crate::scene::PanelInput,
                              slot: crate::capture::SlotObservation, frame: &crate::paragon::Frame<'_>) -> bool {
        if self.slot_request(input, frame.height) != Some(request) { return false; }
        let previous = self.opens_right;
        let anchor = self.body_edges.zip(self.card_bounds()[0]);
        self.opens_right = request.resolve(slot, previous, frame, anchor).0;
        self.checked_slot = Some(request.checked(frame.height, anchor, self.opens_right));
        previous != self.opens_right
    }

    #[cfg(test)]
    pub fn cycle_comparison(&mut self) -> bool {
        let index = usize::from(self.cards[0].active().is_none());
        let track = &mut self.cards[index];
        if track.views.len() < 2 { return false; }
        let Selection::View(i) = track.selected else { return false };
        track.selected = Selection::View((i + 1) % track.views.len());
        true
    }

    pub(crate) fn revoke_input(&mut self) {
        self.inventory_y = None;
        self.focus = rune_item::Focus::default();
        self.clear();
        self.retire_cancelled();
    }

    pub fn clear(&mut self) -> bool {
        self.wheel_slot = None;
        self.bag_hover = BagHover::default();
        // Live cancellations still owe one reply per ticket. A failed model
        // load ends the worker without replying, possibly behind a queued result.
        if self.in_flight.is_some() && self.unavailable.get().is_some() {
            self.in_flight = None;
            self.queued_equipped = None;
            while self.response.try_recv().is_ok() {}
        }
        self.clear_cards().0
    }

    fn clear_cards(&mut self) -> (bool, Option<CachedCard>) {
        self.next_locate = Instant::now();
        self.opens_right = None;
        self.checked_slot = None;
        self.body_edges = None;
        self.lone_worn = false;
        self.comparison = Default::default();
        self.comparison_focus = None;
        let [hovered, equipped] = &mut self.cards;
        let (changed, cached) = hovered.clear_with_cache();
        let changed = changed | equipped.clear();
        if self.in_flight.is_some() {
            self.publish_generations();
        }
        (changed, cached)
    }

    fn publish_generations(&self) {
        for (live, track) in self.generations.iter().zip(&self.cards) {
            live.store(track.generation, Ordering::Relaxed);
        }
    }

    pub fn take_scan_trace(&mut self) -> Option<serde_json::Value> {
        self.scan_traces.pop_front()
    }

    pub(crate) fn take_frame_timing(&mut self) -> Option<AffixFrameTiming> {
        self.frame_timing.take()
    }

    pub fn scans_started(&self) -> u64 {
        self.scans_started
    }

    pub fn comparison_waiting_for_frame(&self) -> bool {
        self.in_flight == Some((0, self.cards[0].generation))
            && self.queued_equipped.is_none()
            && self.cards[1].missed_frames == 0
            && self.cards[1].opening.as_ref().is_some_and(|card| card.attempts == 0)
    }

    pub fn wait_for_reply(&self, timeout: Duration) {
        // Only wake the loop. The next tick still validates the cursor,
        // scene, generation and frame before consuming either response.
        if self.in_flight.is_none() || self.unavailable.get().is_some() {
            thread::sleep(timeout);
            return;
        }
        let start = Instant::now();
        if let Err(mpsc::RecvTimeoutError::Disconnected) = self.wake.recv_timeout(timeout) {
            // A closed signal channel returns immediately on every poll.
            // Keep the remaining wait without consuming a buffered reply.
            thread::sleep(timeout.saturating_sub(start.elapsed()));
        }
    }

    /// A newly located hovered card and whether it can already be submitted.
    pub fn hovered_card_ocr_ready(&self, hover: Instant) -> Option<bool> {
        let hovered = &self.cards[0];
        hovered.opening.as_ref()
            .filter(|opening| hovered.missed_frames == 0 && opening.first_seen >= hover)
            // A rejected preview can still occupy the worker. Keep the
            // bounded confirmation cadence until its replacement can run.
            .map(|opening| !opening.preview && (opening.attempts != 0
                || (self.in_flight.is_none() && opening.can_scan(Instant::now()))))
    }

    pub fn equipment_hover_empty(&self) -> bool {
        self.focus == rune_item::Focus::Equipment
            && self.in_flight.is_none() && self.queued_equipped.is_none()
            && self.cards.iter().all(|track| track.opening.is_none() && track.cached.is_none())
    }

    pub fn capture_activity(&self, now: Instant) -> bool {
        self.cards.iter().any(|track| {
            track.missed_frames == 1 || track.opening.as_ref().is_some_and(|card| {
                card.attempts == 0 && now.saturating_duration_since(card.first_seen) < MAX_OPENING_WAIT
            })
        })
    }

    #[cfg(test)]
    pub fn update(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        targets: &[GearAffixes],
        equipment_tab: bool,
        cursor_x: i32,
        new_frame: bool,
        trace_hover: Option<Instant>,
    ) -> bool {
        let focus = equipment_tab.then(|| EquipmentFocus::detect(frame, size, cursor_x, self.inventory_y));
        self.update_cards(frame, size, targets, focus, cursor_x, new_frame, trace_hover, None, CardEvidence::Unavailable)
    }

    pub(crate) fn update_equipment(
        &mut self, frame: &crate::paragon::Frame<'_>, targets: &[GearAffixes],
        focus: EquipmentFocus, (x, y): (i32, i32), fresh: bool, hover: Option<Instant>,
    ) -> bool {
        self.set_inventory_y(y);
        self.update_cards(frame.pixels, (frame.width, frame.height), targets, Some(focus), x, fresh, hover, None, CardEvidence::Unavailable)
    }

    #[cfg(test)]
    pub(crate) fn update_global(&mut self, frame: &[u8], size: (usize, usize),
        targets: &[GearAffixes], fresh: bool, hover: Option<Instant>) -> bool {
        self.update_global_at(frame, size, targets, -1, fresh, hover, CardEvidence::Unavailable)
    }

    // A mode change, input handoff or momentary focus loss only clears
    // card identity. A disabled guide or process exit can also retire the
    // GPU models. Never block the foreground thread waiting for the worker.
    #[cfg(feature = "ocr-gpu")]
    pub(crate) fn release_gpu(&mut self) {
        if self.gpu_requested.swap(false, Ordering::AcqRel) {
            self.prepare_sent = false;
            // Full means the worker will observe the flag on an existing
            // request. A queued wake must not undo a newer preparation.
            let _ = self.request.try_send(ScanRequest::ReleaseGpu);
        }
    }

    // Enqueue model initialization only. No pixels, hover or scan ticket
    // accompany a Prepare request, and it never authorizes a card.
    pub(crate) fn prepare_reader(&mut self) -> bool {
        if !self.prepare_sent && self.unavailable.get().is_none() {
            #[cfg(feature = "ocr-gpu")]
            self.gpu_requested.store(true, Ordering::Release);
            match self.request.try_send(ScanRequest::Prepare) {
                Ok(()) => self.prepare_sent = true,
                Err(mpsc::TrySendError::Full(_)) => {}
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    let _ = self.unavailable.set(AffixIssue::OcrUnavailable);
                }
            }
        }
        self.unavailable.get().is_none()
    }

    // Forecast only. A deadline crossed during capture still uses the CPU.
    pub(crate) fn global_search_due(&self, now: Instant) -> bool {
        self.unavailable.get().is_none()
            && (now >= self.next_locate || self.cards.iter().any(|t| t.opening.is_some() || t.cached.is_some()))
    }

    pub(crate) fn update_global_at(&mut self, frame: &[u8], size: (usize, usize),
        targets: &[GearAffixes], source_x: i32, fresh: bool, hover: Option<Instant>, probe: CardEvidence) -> bool {
        let revoked = self.wheel_slot.is_some() && self.clear();
        self.inventory_y = None;
        if fresh { crate::telemetry::count("card_global_frame"); }
        // The source orders the cards but never restricts the global search.
        revoked | self.update_cards(frame, size, targets, None, source_x, fresh, hover, None, probe)
    }

    #[cfg(test)]
    pub(crate) fn update_talisman(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        plan: &Arc<crate::talisman::Plan>,
        pointer: (i32, i32),
        new_frame: bool,
        trace_hover: Option<Instant>,
    ) -> bool {
        let image = crate::paragon::Frame { pixels: frame, width: size.0, height: size.1 };
        self.update_talisman_slot(frame, size, plan, plan.focus(&image, pointer), new_frame, trace_hover)
    }

    pub(crate) fn update_talisman_slot(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        plan: &Arc<crate::talisman::Plan>,
        next: Option<usize>,
        new_frame: bool,
        trace_hover: Option<Instant>,
    ) -> bool {
        let revoked = self.wheel_slot != next && self.clear();
        self.wheel_slot = next;
        let Some(index) = next else {
            self.retire_cancelled();
            return revoked;
        };
        // A pointer crossing into a different socket invalidates even a
        // pending read of the very same charm in the previous socket.
        let (x, y) = crate::talisman::SLOTS[index];
        let (cx, _) = crate::ui_layout::Anchor::Right.xy(size.0 as i32, size.1 as i32, x, y);
        revoked | self.update_cards(frame, size, &[], None, cx, new_frame, trace_hover, Some((plan, index)), CardEvidence::Unavailable)
    }

    /// Release completed work even if the current page has no OCR tasks. No
    /// pixels or results are authorized here, including on an A -> B -> A switch.
    pub(crate) fn retire_cancelled(&mut self) {
        if self.in_flight.is_some() {
            self.collect_replies(None, Instant::now(), false);
        }
    }

    fn collect_replies(&mut self, source: Option<(&[u8], (usize,usize))>, now: Instant, equipment_tab: bool) -> bool {
        let mut changed = false;
        // Both replies can already be waiting after a frame or a cancellation.
        // Retire them before dispatch so a stale pair cannot cost a fresh frame.
        while self.in_flight.is_some() {
            match self.response.try_recv() {
                Ok(ScanReply { card, generation, outcome, pixels, timing, fresh }) => {
                    self.in_flight = self.queued_equipped.take().map(|generation| (1, generation));
                    self.crop_buffer = pixels;
                    let received = timing.as_ref().map(|_| Instant::now());
                    let track = &mut self.cards[card];
                    let current = source.is_some() && generation == track.generation;
                    let reused = current && track.opening.as_ref().is_some_and(|o| o.reused_cell.is_some());
                    let mut reuse_confirmed = None;
                    let applied = current && source.is_some_and(|(frame, size)| {
                        // A cache hit skips OCR, but matching is still asynchronous.
                        // The current frame must satisfy the same identity test as
                        // the dispatch frame, including pixels outside the text stamp.
                        let confirmed = track.opening.as_mut().is_some_and(|opening| {
                            self.bag_hover.confirm_reuse(opening, frame, size, equipment_tab)
                        });
                        if reused { reuse_confirmed = Some(confirmed); }
                        confirmed && track.apply_scan(outcome, frame, size, now)
                    });
                    let reuse_applied = reused && applied && track.active().is_some();
                    if reuse_confirmed == Some(false) { crate::telemetry::count("card_reuse_rejected"); }
                    if reuse_applied { crate::telemetry::count("card_reuse_applied"); }
                    crate::telemetry::count(if !current { "card_reply_expired" }
                        else if applied { "card_reply_applied" } else { "card_reply_rejected" });
                    #[cfg(test)]
                    {
                        self.replay_cache.reuse_rejected += u64::from(reuse_confirmed == Some(false));
                        self.replay_cache.expired_replies += u64::from(!current);
                        self.replay_cache.applied_replies += u64::from(applied);
                        self.replay_cache.rejected_replies += u64::from(current && !applied);
                        self.replay_cache.reuse_applied += u64::from(reuse_applied);
                    }
                    if applied && card == 0 && equipment_tab
                        && self.focus == rune_item::Focus::Equipment
                    {
                        if let (Some((_, size)), Some(cell), Some((crop, lines))) = (source, self.bag_hover.cell, fresh) {
                            self.bag_hover.repeats.remember(size, cell, crop, lines, &self.crop_buffer, track);
                        }
                    }
                    changed |= applied;
                    if let (Some((finished, mut trace)), Some(received)) = (timing, received) {
                        let validated = Instant::now();
                        trace["receive_ms"] = serde_json::json!((received - finished).as_secs_f64() * 1000.0);
                        trace["validation_ms"] = serde_json::json!((validated - received).as_secs_f64() * 1000.0);
                        trace["reuse_confirmed"] = serde_json::json!(reuse_confirmed);
                        trace["reuse_applied"] = serde_json::json!(reuse_applied);
                        trace["result_delivery_ms"] =
                            serde_json::json!((validated - finished).as_secs_f64() * 1000.0);
                        trace["current_generation"] = serde_json::json!(current);
                        trace["changed"] = serde_json::json!(applied);
                        self.scan_traces.push_back(trace);
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _ = self.unavailable.set(AffixIssue::OcrUnavailable);
                    break;
                }
            }
        }
        if self.unavailable.get().is_some() {
            changed |= self.clear();
        }
        changed
    }

    fn update_cards(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        targets: &[GearAffixes],
        equipment: Option<EquipmentFocus>,
        cursor_x: i32,
        new_frame: bool,
        trace_hover: Option<Instant>,
        wheel: Option<(&Arc<crate::talisman::Plan>, usize)>,
        probe: CardEvidence,
    ) -> bool {
        if (targets.is_empty() && wheel.is_none()) || self.unavailable.get().is_some() {
            return self.clear();
        }
        // The scene router only enters this path on confirmed equipment
        // pages. A warm session has no card identity: keep it across clear.
        let equipment_tab = equipment.is_some();
        if new_frame && equipment_tab && !self.prepare_reader() {
            return self.clear();
        }
        let now = Instant::now();
        let mut changed = false;
        let mut new_frame = new_frame;
        if equipment_tab && wheel.is_none() && self.inventory_y.is_some() {
            let cell = rune_item::bag_cells(size, cursor_x, self.inventory_y).next();
            let origin = self.bag_hover.cell;
            let tracking = self.cards.iter().any(|t| t.opening.is_some() || t.cached.is_some());
            if self.bag_hover.moved(cell, now, tracking) {
                #[cfg(test)]
                { self.replay_cache.cell_switches += 1; }
                let (cleared, cached) = self.clear_cards();
                changed |= cleared;
                if self.focus == rune_item::Focus::Equipment {
                    if let Some(card) = cached {
                        self.bag_hover.previous = Some((origin, card));
                    }
                }
            }
            // Drain cancelled replies normally, even while ignoring the old pixels.
            new_frame = new_frame && self.bag_hover.accepts_frame(frame, size, now);
        }
        self.frame_timing = trace_hover.filter(|_| new_frame).map(|hover| AffixFrameTiming {
            started_ms: now.saturating_duration_since(hover).as_secs_f64() * 1000.0,
            scan_work_ms: 0.0,
            locate_ms: None,
            located: None,
            equipped: None,
            candidate_since_ms: None,
            stable: None,
            ready: None,
        });
        if !new_frame && self.focus.left_cell(cursor_x, self.inventory_y, size.1) {
            changed |= self.clear();
            self.focus = rune_item::Focus::Empty;
        }
        if new_frame {
            // Use the exact focus that authorized this task. Never rescan
            // the tab strip without this capture's GPU evidence.
            let focus = equipment.unwrap_or_default();
            if focus != self.focus {
                changed |= self.clear();
                self.wheel_slot = wheel.map(|(_, index)| index);
                self.focus = focus;
            }
            if matches!(focus, rune_item::Focus::Equipment | rune_item::Focus::Worn { .. })
            {
                changed |= self.observe_with_probe(frame, size, equipment_tab, cursor_x, now, wheel.is_some(), probe);
            }
        }
        if new_frame && (self.in_flight.is_some() || self.cards.iter().any(|t| t.opening.is_some())) {
            self.publish_generations();
        }
        if let Some(timing) = &mut self.frame_timing {
            timing.scan_work_ms = now.elapsed().as_secs_f64() * 1000.0;
            if let (Some(opening), Some(hover)) = (&self.cards[0].opening, trace_hover) {
                timing.candidate_since_ms =
                    Some(opening.first_seen.saturating_duration_since(hover).as_secs_f64() * 1000.0);
                timing.stable = Some(opening.stable);
            }
        }
        changed |= self.collect_replies(Some((frame,size)), now, equipment_tab && wheel.is_none());
        if self.unavailable.get().is_some() { return changed; }
        if !new_frame || self.queued_equipped.is_some() {
            return changed;
        }
        // Only a fresh, fully lit bag card may overlap the confirmation
        // interval with OCR. Never extend this to retries or comparisons.
        let preview = equipment_tab && wheel.is_none() && self.focus == rune_item::Focus::Equipment
            && self.bag_hover.cell.is_some() && !self.bag_hover.previewed
            && self.bag_hover.resume.is_some_and(|t| now >= t && now - t < Duration::from_millis(250))
            && self.cards[0].opening.as_ref().is_some_and(|c| {
                c.attempts == 0 && c.sample.white == 4 && !c.dispatchable(now, true)
            });
        // While the focus owns the worker we may stage exactly one confirmed
        // comparison so OCR can start as soon as the focus finishes.
        let comparison_only = match self.in_flight {
            None => false,
            Some((0, generation)) if generation == self.cards[0].generation
                && self.cards[0].missed_frames == 0
                && self.cards[1].opening.as_ref().is_some_and(|card| card.stable && card.attempts == 0)
                => true,
            _ => return changed,
        };
        let Some((card_index, generation, card)) = self.cards.iter_mut().enumerate()
            .filter(|(i, track)| track.missed_frames == 0 && (!comparison_only || *i == 1))
            .filter_map(|(index, track)| {
                let card = track.opening.as_mut().filter(|card| {
                    (index == 0 && preview)
                        || card.dispatchable(now, index == 0 && self.focus == rune_item::Focus::Equipment)
                })?;
                Some((index, track.generation, card))
            })
            .min_by_key(|(_, _, card)| card.attempts)
        else {
            return changed;
        };
        let crop = card.bounds;
        let mut target = if let Some((plan, index)) = wheel {
            ScanTarget::Talisman(Arc::clone(plan), index)
        } else if equipment_tab {
            ScanTarget::Equipment(None)
        } else {
            ScanTarget::Global
        };
        let copy_started = self.trace.then(Instant::now);
        let (width, height) = size;
        let mut pixels = std::mem::take(&mut self.crop_buffer);
        pixels.clear();
        pixels.reserve((crop.w * crop.h * 4) as usize);
        for y in crop.y as usize..(crop.y + crop.h) as usize {
            let start = (y * width + crop.x as usize) * 4;
            pixels.extend_from_slice(&frame[start..start + crop.w as usize * 4]);
        }
        if let ScanTarget::Equipment(lines) = &mut target {
            if equipment_tab && card_index == 0 && self.focus == rune_item::Focus::Equipment
                && card.attempts == 0 && (card.stable || card.sample.white == 4)
            {
                if let Some(cell) = self.bag_hover.cell {
                    if let Some(previous) = self.bag_hover.repeats.lookup(size, cell, crop, &pixels, card.sample.white == 4) {
                        // A cache reply would beat preview validation. Recheck the
                        // entire image on the next confirmed frame before sending.
                        if preview {
                            self.crop_buffer = pixels;
                            return changed;
                        }
                        *lines = Some(previous);
                    }
                }
            }
        }
        let reused_cell = match &target {
            ScanTarget::Equipment(Some(_)) => self.bag_hover.cell,
            _ => None,
        };
        // Global reads may be the first GPU user, without an earlier HUD
        // preparation. A CPU-only talisman must never reopen this gate.
        #[cfg(feature = "ocr-gpu")]
        if wheel.is_none() {
            self.gpu_requested.store(true, Ordering::Release);
        }
        match self.request.try_send(ScanRequest::Read(ScanJob {
            card: card_index,
            generation,
            crop,
            height,
            pixels,
            core: if wheel.is_none() { self.core.clone() } else { Vec::new() },
            targets: if wheel.is_none() { targets.to_vec() } else { Vec::new() },
            vocabulary: self.vocabulary.clone(),
            timing: copy_started.map(|started| ScanDispatch {
                scan: self.scans_started + 1,
                attempt: card.attempts + 1,
                preview: preview && card_index == 0,
                first_seen: card.first_seen,
                hover_started: trace_hover,
                queued_at: Instant::now(),
                copy_ms: started.elapsed().as_secs_f64() * 1000.0,
            }),
        }, target)) {
            Ok(()) => {
                if comparison_only {
                    self.queued_equipped = Some(generation);
                } else {
                    self.in_flight = Some((card_index, generation));
                }
                self.scans_started += 1;
                if preview && card_index == 0 {
                    self.bag_hover.previewed = true;
                    card.preview = true;
                }
                card.reused_cell = reused_cell;
                if reused_cell.is_some() { crate::telemetry::count("card_reuse_sent"); }
                if card.attempts != 0 { crate::telemetry::count("card_retry_sent"); }
                #[cfg(test)]
                if reused_cell.is_some() { self.replay_cache.reuse_sent += 1; }
                card.attempts += 1;
                card.submitted = Some(card.sample.clone());
                if let Some(timing) = &mut self.frame_timing {
                    timing.ready = Some(if card.preview {
                        "preview"
                    } else if card.stable {
                        "stable"
                    } else if card.faded {
                        "fade"
                    } else {
                        "deadline"
                    });
                }
            }
            Err(mpsc::TrySendError::Full(ScanRequest::Read(job, _))) => self.crop_buffer = job.pixels,
            Err(mpsc::TrySendError::Full(_)) => unreachable!(),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                let _ = self.unavailable.set(AffixIssue::OcrUnavailable);
                changed |= self.clear();
            }
        }
        changed
    }
}

fn nearby(a: RectI, b: RectI, height: usize) -> bool {
    (a.x - b.x).abs() <= (height as i32 / 32).max(8)
        && (a.y - b.y).abs() <= (height as i32 / 15).max(16)
}

fn translated(rect: RectI, (dx, dy): (i32, i32)) -> RectI {
    RectI { x: rect.x + dx, y: rect.y + dy, ..rect }
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct OcrLine {
    pub(crate) text: String,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: i32,
    pub(crate) h: i32,
}

#[derive(Deserialize)]
pub(crate) struct OcrResponse {
    pub(crate) lines: Vec<OcrLine>,
    pub(crate) timing: Option<serde_json::Value>,
}

pub(crate) fn tooltip_crop(width: usize, height: usize, cursor: (i32, i32)) -> Option<RectI> {
    let (x, y) = cursor;
    let w = width as i32;
    if !(0..w).contains(&x) || !(0..height as i32).contains(&y) {
        return None;
    }
    // Trace both possible tooltip columns on the card side of the slot.
    let span = height as i32;
    let (left, right) = if x < w / 2 {
        (x, (x + span).min(w))
    } else {
        ((x - span).max(0), x)
    };
    Some(RectI {
        x: left,
        y: 0,
        w: right - left,
        h: height as i32,
    })
}

#[cfg(test)]
mod fade_replay;
#[cfg(test)]
pub(crate) mod real_cards;
#[cfg(test)]
mod tests;
