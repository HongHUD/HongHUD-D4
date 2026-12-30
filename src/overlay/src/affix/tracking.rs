//! Card identity across observations. Pending OCR and accepted results share
//! one generation, revoked together on replacement or loss of the card.
use super::{
    nearby, repeat, rune_item, stamp::text_edge, AffixIssue, AffixView, RectI, ScanOutcome,
    Selection, TextStamp, MAX_ATTEMPTS, MAX_OPENING_WAIT,
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct BagHover {
    pub(super) repeats: repeat::History,
    pub(super) previewed: bool,
    pub(super) cell: Option<(i32, i32)>,
    pub(super) resume: Option<Instant>,
    pub(super) previous: Option<(Option<(i32, i32)>, CachedCard)>,
}

impl BagHover {
    pub(super) fn confirm_reuse(&self, opening: &mut OpeningCard, frame: &[u8], size: (usize, usize), equipment: bool) -> bool {
        let Some(cell) = opening.reused_cell.take() else { return true };
        if equipment && self.cell == Some(cell) && self.repeats.confirm(size, cell, opening, frame) {
            return true;
        }
        // No OCR attempt was spent. The next fresh frame may start a full read.
        opening.discard_speculative();
        false
    }

    pub(super) fn moved(&mut self, cell: Option<(i32, i32)>, now: Instant, tracking: bool) -> bool {
        // The first move into the bag is free only when there is no prior
        // source. A read of a worn or stash item must never inherit this cell.
        let switched = self.cell != cell && (self.cell.is_some() || tracking);
        self.cell = cell;
        if switched {
            self.previewed = false;
            // WGC can still show the previous rail for two 30 ms samples.
            self.resume = Some(now + Duration::from_millis(70));
        }
        switched
    }

    pub(super) fn accepts_frame(&mut self, frame: &[u8], size: (usize, usize), now: Instant) -> bool {
        let Some(resume) = self.resume else { return true };
        if let Some((origin, card)) = &self.previous {
            // A stalled capture can repeat fully lit text well past the rail
            // delay. Watch even the skipped frames for disappearance. Once
            // the old rim is gone allow identical items at identical positions.
            if self.cell != *origin
                && (now < resume + Duration::from_millis(430)
                    || origin.is_some_and(|cell| rune_item::highlighted(frame, size, cell)))
                && card.stamp.matches(frame, size, card.offset)
            {
                return false;
            }
            self.previous = None;
        }
        now >= resume
    }
}

#[derive(Default)]
pub(super) struct CardTrack {
    pub(super) generation: u64,
    pub(super) missed_frames: u8,
    pub(super) opening: Option<OpeningCard>,
    pub(super) cached: Option<CachedCard>,
    pub(super) issue: Option<AffixIssue>,
    pub(super) views: Vec<AffixView>,
    pub(super) selected: Selection,
}

// Two edges of a metal rail can alternate as the scene behind it changes.
// Only suppress horizontal jitter while the same text still occupies the
// same pixels. Preserve vertical changes for scrolling and partial cards.
pub(super) fn steady_rails(old: RectI, mut next: RectI, stationary: bool, height: usize) -> RectI {
    let tolerance = (height as i32 / 40).max(2);
    if stationary && (old.x - next.x).abs() <= tolerance
        && (old.x + old.w - next.x - next.w).abs() <= tolerance
    {
        next.x = old.x;
        next.w = old.w;
    }
    next
}

impl CardTrack {
    pub(super) fn active(&self) -> Option<&AffixView> {
        let Selection::View(index) = self.selected else { return None };
        self.views.get(index)
    }

    fn discard_views(&mut self) -> bool {
        self.selected = Selection::default();
        let changed = !self.views.is_empty();
        self.views.clear();
        changed
    }
    pub(super) fn clear(&mut self) -> bool {
        self.clear_with_cache().0
    }

    pub(super) fn clear_with_cache(&mut self) -> (bool, Option<CachedCard>) {
        let cached = self.cached.take();
        if self.opening.take().is_some() || cached.is_some() {
            self.generation = self.generation.wrapping_add(1);
        }
        self.missed_frames = 0;
        let had_issue = self.issue.take().is_some();
        (self.discard_views() || had_issue, cached)
    }

    pub(super) fn observe(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        bounds: Option<RectI>,
        text_at_last_position: bool,
        now: Instant,
    ) -> bool {
        let Some(bounds) = bounds else {
            if text_at_last_position {
                self.missed_frames = 0;
                return false;
            }
            if self.opening.is_none() && self.cached.is_none() {
                return false;
            }
            self.missed_frames = self.missed_frames.saturating_add(1);
            // A rail miss alone is harmless (verified above). When neither
            // the card nor its text survived, do not publish even one more tick.
            if self.cached.is_some() || self.missed_frames >= 2 {
                return self.clear();
            }
            return self.issue.take().is_some();
        };
        self.missed_frames = 0;

        if let Some(cached) = &mut self.cached {
            let offset = if text_at_last_position && cached.stamp.inside(bounds, cached.offset) {
                Some(cached.offset)
            } else {
                cached.stamp.align(frame, size, bounds, cached.offset)
            };
            if let Some(offset) = offset {
                self.opening = None;
                if cached.complete || bounds.y + bounds.h <= cached.bounds.y + cached.bounds.h + 40 {
                    cached.bounds = steady_rails(cached.bounds, bounds,
                        offset == cached.offset, size.1);
                } else {
                    return self.clear();
                }
                let moved = (offset.0 - cached.offset.0, offset.1 - cached.offset.1);
                cached.offset = offset;
                if moved != (0, 0) {
                    for view in &mut self.views { view.translate(moved); }
                    return !self.views.is_empty();
                }
                return false;
            }
        }

        if let Some(opening) = self.opening.as_mut() {
            let previous = opening.bounds;
            if opening.observe(frame, size, bounds, now) {
                if opening.preview {
                    if previous != bounds || !opening.stable || opening.sample.white < 4
                        || !opening.submitted.as_ref().is_some_and(|s| opening.sample.similar(s, 3))
                    {
                        self.generation = self.generation.wrapping_add(1);
                        opening.discard_speculative();
                    } else {
                        opening.preview = false;
                    }
                }
                return false;
            }
        }
        self.generation = self.generation.wrapping_add(1);
        self.opening = Some(OpeningCard::new(frame, size, bounds, now));
        self.cached = None;
        self.issue.take().is_some() | self.discard_views()
    }

    pub(super) fn apply_scan(
        &mut self,
        outcome: ScanOutcome,
        frame: &[u8],
        size: (usize, usize),
        now: Instant,
    ) -> bool {
        let Some(opening) = &mut self.opening else {
            return false;
        };
        // A response may beat the next successful capture. Do not publish
        // unconfirmed pixels or charge the regular retry budget.
        if opening.preview {
            opening.discard_speculative();
            return false;
        }
        opening.retry_at = now + Duration::from_millis(24);
        if self.missed_frames > 0 && (self.missed_frames != 1 || !opening.worn_only_frame
            || !matches!(outcome, Ok(Some(_))))
        {
            return false;
        }
        // Failure replies carry no row stamp to align. Do not let them
        // describe a different card while its new text is settling.
        if !matches!(outcome, Ok(Some(_))) && opening.submitted.as_ref().is_some_and(|old| {
            opening.sample.values != old.values && !opening.sample.similar(old, 15)
        }) {
            return false;
        }
        let (issue, result) = match outcome {
            Ok(Some(result)) => (result.issue, Some(result)),
            Ok(None) => (Some(AffixIssue::ReadFailed), None),
            Err(issue) => (Some(issue), None),
        };
        if let Some(mut result) = result {
            let offset = if self.missed_frames == 1 {
                if issue.is_some() || !result.stamp.inside(opening.bounds, (0, 0))
                    || !result.views.iter().any(|v| {
                        v.has_affix_body && result.stamp.covers(v.title_rect)
                            && v.rows.iter().any(|&row| {
                                row.y >= v.title_rect.y + v.title_rect.h && result.stamp.covers(row)
                            })
                    })
                    || !result.stamp.matches(frame, size, (0, 0))
                {
                    return false;
                }
                self.missed_frames = 0;
                (0, 0)
            } else {
                let Some(offset) = result.stamp.align(frame, size, opening.bounds, (0, 0)) else {
                    return false;
                };
                offset
            };
            if matches!(issue, Some(AffixIssue::ReadFailed | AffixIssue::Incomplete))
                && opening.attempts < MAX_ATTEMPTS
            {
                return false;
            }
            for view in &mut result.views { view.translate(offset); }
            self.cached = Some(CachedCard {
                stamp: result.stamp,
                bounds: opening.bounds,
                offset,
                complete: issue != Some(AffixIssue::Incomplete),
            });
            self.opening = None;
            self.selected = Selection::default();
            self.views = result.views;
        } else if opening.attempts < MAX_ATTEMPTS {
            return false;
        }
        let changed = !self.views.is_empty() || self.issue != issue;
        self.issue = issue;
        changed
    }
}

#[cfg_attr(test, derive(Clone))]
pub(super) struct CachedCard {
    pub(super) stamp: TextStamp,
    pub(super) bounds: RectI,
    pub(super) offset: (i32, i32),
    complete: bool,
}

pub(super) struct OpeningCard {
    pub(super) preview: bool,
    pub(super) reused_cell: Option<(i32, i32)>,
    pub(super) anchor: RectI,
    pub(super) bounds: RectI,
    pub(super) first_seen: Instant,
    pub(super) sample: OpeningEdges,
    pub(super) submitted: Option<OpeningEdges>,
    pub(super) worn_only_frame: bool,
    pub(super) stable: bool,
    pub(super) faded: bool,
    pub(super) attempts: u8,
    pub(super) retry_at: Instant,
}

impl OpeningCard {
    pub(super) fn discard_speculative(&mut self) {
        self.preview = false;
        self.reused_cell = None;
        self.submitted = None;
        self.attempts = 0;
    }

    pub(super) fn new(frame: &[u8], size: (usize, usize), bounds: RectI, now: Instant) -> Self {
        Self {
            preview: false,
            reused_cell: None,
            anchor: bounds,
            bounds,
            first_seen: now,
            sample: OpeningEdges::sample(frame, size, bounds),
            submitted: None,
            worn_only_frame: false,
            stable: false,
            faded: false,
            attempts: 0,
            retry_at: now,
        }
    }

    pub(super) fn observe(&mut self, frame: &[u8], size: (usize, usize), bounds: RectI, now: Instant) -> bool {
        self.worn_only_frame = false;
        let previous = self.bounds;
        let near_anchor = nearby(self.anchor, bounds, size.1);
        let band = (size.1 as i32 / 32).max(8);
        let bottom = bounds.y + bounds.h;
        let previous_bottom = previous.y + previous.h;
        if !near_anchor {
            let overlap = bottom.min(previous_bottom) - bounds.y.max(previous.y);
            if (bounds.x - previous.x).abs() > band
                || (bounds.w - previous.w).abs() > band
                || overlap * 4 < bounds.h.min(previous.h) * 3
            {
                return false;
            }
        }

        let sample = OpeningEdges::sample(frame, size, self.anchor);
        let unchanged = sample.similar(&self.sample, 9);
        // A rail fragment can have a different bottom as well as a different
        // top. Keep its generation only when both bounds cover the same
        // sampled body and the text at those screen positions survived.
        if !near_anchor && (bottom - previous_bottom).abs() > band
            && !(unchanged && sample.inside(previous) && sample.inside(bounds)
                && sample.shares_text_with(&self.sample))
        {
            return false;
        }
        self.stable = unchanged && self.confirmed(now);
        self.faded = !unchanged && self.attempts == 0 && self.confirmed(now)
            && now - self.first_seen < MAX_OPENING_WAIT && near_anchor
            && calibrated_fade(size)
            && (bounds.x - previous.x).abs() <= 16 && (bounds.w - previous.w).abs() <= 24
            && (bounds.y - previous.y).abs() <= 8 && (bounds.h - previous.h).abs() <= 32
            && sample.inside(bounds) && sample.finished_fade(&self.sample);
        if let Some(old) = &self.submitted {
            // A new item's body can replace a pending scan at identical
            // coordinates. Keep minor fade/rail variations in the same job.
            if sample.values != old.values && !sample.similar(old, 15)
                && (self.stable || !sample.shares_text_with(old))
            {
                return false;
            }
        }
        self.bounds = bounds;
        self.sample = sample;
        true
    }

    pub(super) fn text_at(&self, frame: &[u8], size: (usize, usize), bounds: RectI) -> bool {
        let before = self.submitted.as_ref().unwrap_or(&self.sample);
        if !before.inside(bounds) { return false; }
        let current = OpeningEdges::sample(frame, size, self.anchor);
        current.shares_text_with(before) && current.similar(before, 9)
    }

    pub(super) fn confirmed(&self, now: Instant) -> bool {
        now - self.first_seen >= Duration::from_millis(14)
    }

    // Early submission is only for the focused equipment tooltip. Keep the
    // standard path for the comparison, loose socketables and retries.
    pub(super) fn dispatchable(&self, now: Instant, focus: bool) -> bool {
        self.can_scan(now) || (focus && self.faded && self.attempts == 0 && now >= self.retry_at)
    }

    pub(super) fn can_scan(&self, now: Instant) -> bool {
        self.attempts < MAX_ATTEMPTS && now >= self.retry_at
            && (self.stable || now - self.first_seen >= MAX_OPENING_WAIT)
    }
}

// Static screenshots do not establish the transition time or the compositor
// noise envelope. Other clients use normal stability and exact crop identity.
pub(super) fn calibrated_fade(client: (usize, usize)) -> bool {
    client == (2560, 1440)
}

#[derive(Clone)]
pub(super) struct OpeningEdges {
    pub(super) area: RectI,
    pub(super) values: Vec<u8>,
    pub(super) white: u8,
}

impl OpeningEdges {
    fn sample(frame: &[u8], (width, height): (usize, usize), card: RectI) -> Self {
        let step = (height as i32 / 288).max(1);
        let radius = (step / 2).max(1);
        let left = (card.x + card.w / 10).max(radius);
        let right = (card.x + 2 * card.w / 3).min(width as i32 - radius);
        let top = (card.y + card.h / 10).max(radius);
        let bottom = (card.y + 4 * card.h / 5).min(height as i32 - radius);
        let mut edges = Vec::new();
        let mut white = 0u8;
        for y in (top..bottom).step_by(step as usize) {
            for x in (left..right).step_by(step as usize) {
                let edge = text_edge(frame, width, x, y, radius).saturating_sub(24);
                edges.push(edge);
                if calibrated_fade((width, height)) && white < 4 && edge >= 48 {
                    // Native white lettering in the body, not a colored glow.
                    let p = &frame[(y as usize * width + x as usize) * 4..];
                    if p[1] >= 230 && p[2] >= p[1] && p[1] >= p[0] && p[2] - p[0] <= 36 {
                        white += 1;
                    }
                }
            }
        }
        Self {
            area: RectI {
                x: left - radius,
                y: top - radius,
                w: right - left + 2 * radius,
                h: bottom - top + 2 * radius,
            },
            values: edges,
            white,
        }
    }

    // Two frames can show the same glyphs at different opacities. Consider
    // only a newly opaque frame for the first read. Never use this test for
    // keeping a pending scan, accepting a reply or reusing an existing view.
    pub(super) fn finished_fade(&self, old: &Self) -> bool {
        if self.white < 4 || self.area != old.area || self.values.len() != old.values.len() {
            return false;
        }
        // Restore the noise floor removed by sample() for the bright edges
        // used here. A missing line, motion, or a localized change must not
        // pass as a uniform gain. Only consider rising contrast.
        let edges = self.values.iter().zip(&old.values).enumerate()
            .filter(|(_, (&a, &b))| a.max(b) >= 48)
            .map(|(i, (&a, &b))| (i, i64::from(a) + 24, i64::from(b) + 24));
        let (mut current, mut previous, mut count) = (0i64, 0i64, 0usize);
        let (mut first, mut last) = (self.values.len(), 0);
        for (i, a, b) in edges.clone() {
            current += a;
            previous += b;
            count += 1;
            first = first.min(i);
            last = i;
        }
        if count < 80 || last - first < self.values.len() / 4
            || current * 10 < previous * 11 || current > previous * 2
        {
            return false;
        }
        let mut error = 0;
        for (_, a, b) in edges {
            let residual = (a * previous - b * current).abs();
            if residual > 32 * previous {
                return false;
            }
            error += residual;
        }
        error * 25 <= current * previous
    }

    fn inside(&self, card: RectI) -> bool {
        self.area.x >= card.x && self.area.x + self.area.w <= card.x + card.w
            && self.area.y >= card.y && self.area.y + self.area.h <= card.y + card.h
    }

    fn shares_text_with(&self, previous: &Self) -> bool {
        self.values.iter().zip(&previous.values)
            .filter(|&(&a, &b)| a.min(b) >= 32)
            .take(16)
            .count() == 16
    }

    fn similar(&self, previous: &Self, tolerance: u32) -> bool {
        let (strength, difference) = self.values.iter().zip(&previous.values)
            .fold((0u32, 0u32), |(strength, difference), (&a, &b)| {
                (strength + u32::from(a.max(b)), difference + u32::from(a.abs_diff(b)))
            });
        strength > 0 && difference * 100 <= strength * tolerance
    }
}
