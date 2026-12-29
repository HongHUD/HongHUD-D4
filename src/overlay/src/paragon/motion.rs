//! Validate a previous fit and track panning. Drag compensation is display-only.
use super::{Alignment, Field, Frame};
use std::time::{Duration, Instant};

// Compare small patches inside grid cells against the last absolute fit.
// No samples are taken on the four rails, between cells, or over the search UI.
pub(super) struct NodeReference {
    samples: Vec<(usize, usize, u8)>,
    pub(super) offset: (i32, i32),
    pub(super) field: Field,
}

impl NodeReference {
    pub(super) fn at(frame: &Frame<'_>, field: Field, alignment: &Alignment) -> Self {
        let clip = field.clip;
        let left = ((clip.x as f32 - alignment.x) / alignment.step_x).ceil() as i32;
        let top = ((clip.y as f32 - alignment.y) / alignment.step_y).ceil() as i32;
        let cols = (clip.w as f32 / alignment.step_x).ceil() as i32;
        let rows = (clip.h as f32 / alignment.step_y).ceil() as i32;
        let mut samples = Vec::new();
        for row in top..top + rows {
            for col in left..left + cols {
                let (cx, cy) = alignment.point(col, row);
                for (dx, dy) in [(-0.13, 0.08), (0.09, -0.12)] {
                    let x = (cx + dx * alignment.step_x).round();
                    let y = (cy + dy * alignment.step_y).round();
                    if !field.covers(x, y, frame) {
                        continue;
                    }
                    let (x, y) = (x as usize, y as usize);
                    let value = frame.neutral(x, y);
                    // Dark background is abundant and cannot establish a lock.
                    if value >= 34 {
                        samples.push((x, y, value));
                    }
                }
            }
        }
        Self {
            samples,
            offset: (0, 0),
            field,
        }
    }

    pub(super) fn agrees(&self, frame: &Frame<'_>) -> bool {
        self.match_error(frame, self.offset, false).is_some()
    }

    // Use the last absolutely located image as the reference for the whole
    // drag. Never accumulate subpixel errors or move marks on cursor input alone.
    fn match_error(&self, frame: &Frame<'_>, offset: (i32, i32), coarse: bool) -> Option<u32> {
        let stride = if coarse {
            (self.samples.len() / 64).max(1)
        } else {
            1
        };
        let (mut seen, mut changed, mut total) = (0, 0, 0u32);
        for &(x, y, value) in self.samples.iter().step_by(stride) {
            let (x, y) = (x as i32 + offset.0, y as i32 + offset.1);
            if !self.field.covers(x as f32, y as f32, frame) {
                continue;
            }
            let difference = frame.neutral(x as usize, y as usize).abs_diff(value);
            seen += 1;
            changed += usize::from(difference > 12);
            total += u32::from(difference.min(32));
        }
        if seen < 24
            || seen * stride * 2 < self.samples.len()
            || (!coarse && changed * 100 >= seen * 14)
        {
            return None;
        }
        Some(total * 256 / seen as u32)
    }

    pub(super) fn follow_pan(&mut self, frame: &Frame<'_>, delta: (f32, f32)) -> Option<(i32, i32)> {
        let old = self.offset;
        let mut best = old;
        let mut error = u32::MAX;
        // A compositor frame can precede or follow the cursor reading. Search
        // around both possibilities and validate against node interiors.
        for gain in [0.0, 1.0, 1.25] {
            let guess = (
                old.0 + (delta.0 * gain).round() as i32,
                old.1 + (delta.1 * gain).round() as i32,
            );
            for dy in (-12..=12).step_by(4) {
                for dx in (-12..=12).step_by(4) {
                    let candidate = (guess.0 + dx, guess.1 + dy);
                    if let Some(score) = self.match_error(frame, candidate, true) {
                        if score < error {
                            error = score;
                            best = candidate;
                        }
                    }
                }
            }
        }
        let center = best;
        let mut solution = None;
        error = u32::MAX;
        for dy in -3..=3 {
            for dx in -3..=3 {
                let candidate = (center.0 + dx, center.1 + dy);
                if let Some(score) = self.match_error(frame, candidate, false) {
                    if score < error {
                        error = score;
                        solution = Some(candidate);
                    }
                }
            }
        }
        let found = solution?;
        self.offset = found;
        Some((found.0 - old.0, found.1 - old.1))
    }
}

// Keep display compensation separate from the measured pose. A blank-tile
// press permits a bounded preview until the first moving image arrives.
pub(super) struct DragDisplay {
    cell: (f32, f32),
    start: (f32, f32),
    pointer: (f32, f32),
    pub(super) pitch: f32,
    history: std::collections::VecDeque<(Instant, (f32, f32))>,
    last_visual: (f32, f32),
    pub(super) composited: bool,
    pub(super) blank_press: bool,
    input_started: Option<Instant>,
    last_motion: Instant,
    pub(super) confirmed: bool,
}

impl DragDisplay {
    pub(super) fn new(a: &Alignment, field: Field, pointer: (f32, f32), now: Instant) -> Self {
        let cx = (field.clip.x + field.clip.w / 2) as f32;
        let cy = (field.clip.y + field.clip.h / 2) as f32;
        let cell = (
            ((cx - a.x) / a.step_x).round(),
            ((cy - a.y) / a.step_y).round(),
        );
        let start = (a.x + cell.0 * a.step_x, a.y + cell.1 * a.step_y);
        Self {
            cell,
            start,
            pitch: a.pitch(),
            pointer,
            history: Default::default(),
            last_visual: start,
            composited: false,
            blank_press: false,
            input_started: None,
            last_motion: now,
            confirmed: false,
        }
    }

    pub(super) fn correction(
        &mut self,
        a: &Alignment,
        pointer: (f32, f32),
        now: Instant,
    ) -> Option<(f32, f32)> {
        if (a.pitch() / self.pitch - 1.0).abs() > 0.015 {
            return None;
        }
        // D4 pans 1.2 screen pixels per physical pointer pixel. Check that
        // relationship on each image before using it for the displayed layer.
        let predicted = (
            self.start.0 + (pointer.0 - self.pointer.0) * 1.2,
            self.start.1 + (pointer.1 - self.pointer.1) * 1.2,
        );
        let visual = (a.x + self.cell.0 * a.step_x, a.y + self.cell.1 * a.step_y);
        let distance = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).hypot(p.1 - q.1);
        while self
            .history
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_millis(110))
        {
            self.history.pop_front();
        }
        self.history.push_back((now, predicted));
        let agrees = self
            .history
            .iter()
            .any(|(_, p)| distance(*p, visual) <= self.pitch * 0.17)
            || self
                .history
                .iter()
                .zip(self.history.iter().skip(1))
                .any(|((_, u), (_, v))| {
                    let (dx, dy) = (v.0 - u.0, v.1 - u.1);
                    let frac = (((visual.0 - u.0) * dx + (visual.1 - u.1) * dy)
                        / (dx * dx + dy * dy).max(1.0))
                    .clamp(0.0, 1.0);
                    distance((u.0 + frac * dx, u.1 + frac * dy), visual) <= self.pitch * 0.12
                });
        if !agrees {
            return None;
        }
        if distance(visual, self.last_visual) > 2.0 {
            self.last_motion = now;
            self.last_visual = visual;
            if distance(visual, self.start) > self.pitch * 0.09
                && distance(predicted, self.start) > self.pitch * 0.10
            {
                self.confirmed = true;
            }
        }
        if distance(predicted, self.start) >= 3.0 {
            self.input_started.get_or_insert(now);
        }
        let limit = if self.confirmed
            && now.duration_since(self.last_motion) <= Duration::from_millis(75)
        {
            0.8
        } else if !self.confirmed
            && self.blank_press
            && self
                .input_started
                .is_some_and(|t| now.duration_since(t) <= Duration::from_millis(70))
        {
            // A verified empty tile can start a pan while capture still shows the
            // stationary board. Stop the bounded preview if no node actually moves.
            0.40
        } else {
            return Some((0.0, 0.0));
        };
        // Interpolate in input time, including across a direction change. At
        // submission the game and the layered window both still await presentation.
        // The fast composition plane can otherwise display the cursor ahead of
        // the game image. Follow the recent path, preserving its turning points.
        let at = now - Duration::from_millis(if self.composited { 20 } else { 3 });
        let mut target = self.history.front()?.1;
        for (&(t0, p0), &(t1, p1)) in self.history.iter().zip(self.history.iter().skip(1)) {
            if t1 <= at {
                target = p1;
                continue;
            }
            let mix = at.saturating_duration_since(t0).as_secs_f32()
                / t1.duration_since(t0).as_secs_f32().max(0.0001);
            target = (p0.0 + (p1.0 - p0.0) * mix, p0.1 + (p1.1 - p0.1) * mix);
            break;
        }
        let cap = (self.pitch * limit / distance(target, visual).max(1.0)).min(1.0);
        Some(((target.0 - visual.0) * cap, (target.1 - visual.1) * cap))
    }
}
