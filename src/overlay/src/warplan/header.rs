//! ActivityLevel in WarPlans and WarPlanActivities uses font 1300.
//! Read its complete fraction, separately from SkillPointsAvailable.
//! The tab and guide never provide missing digits or a denominator.
use super::Mouse;
use crate::ui_layout::correlation;

const GLYPHS: &[u8; 11 * 160] = include_bytes!("../../../../data/scene-digits.bin");

impl Mouse<'_> {
    // Isolate the original colored strokes. For the points counter a gold
    // diamond sits outside this box. A clipped group cannot be a single digit.
    fn strokes(&self, area: [i32; 4], points: bool) -> Option<[i32; 4]> {
        let [x, y, w, h] = area;
        let (x0, y0) = self.pos(x, y);
        let (x1, y1) = self.pos(x + w, y + h);
        let strength = |u, v| {
            let [r, g, b] = self.0.color(u, v);
            (r - b).min(if points { r } else { 2 * g })
        };
        let mut peak = 0;
        for v in y0..y1 {
            for u in x0..x1 {
                peak = peak.max(strength(u, v));
            }
        }
        if peak < 34 {
            return None;
        }
        let cut = (peak / 3).max(22);
        let (mut l, mut t, mut r, mut b) = (x1, y1, x0, y0);
        for v in y0..y1 {
            for u in x0..x1 {
                if strength(u, v) >= cut {
                    l = l.min(u);
                    t = t.min(v);
                    r = r.max(u);
                    b = b.max(v);
                }
            }
        }
        (l > x0 && t > y0 && r + 1 < x1 && b + 1 < y1 && r > l && b > t).then_some([
            l,
            t,
            r + 1,
            b + 1,
        ])
    }

    pub(super) fn activity_level(&self) -> Option<u32> {
        let [left, top, right, bottom] = self.strokes([1937, 200, 65, 23], false)?;
        let scale = self.0.height as f32 / 1152.;
        let height = (bottom - top) as f32;
        if !(12.5..=17.).contains(&(height / scale)) {
            return None;
        }
        let width = (right - left) as f32;
        let pitch = 9.5 * scale;
        let count = (width / pitch + 0.42).round() as usize;
        if !(3..=7).contains(&count) {
            return None;
        }
        let first = right as f32 + 0.8 * scale - (count as f32 - 0.25) * pitch;
        // The level is left-aligned. Dropping a hidden leading digit must
        // not turn the remaining suffix into a shorter complete fraction.
        if (first - left as f32).abs() > pitch * 0.45
            || (first - self.pos(1939, 0).0 as f32).abs() > pitch * 0.5
        {
            return None;
        }
        let mut value = None;
        for split in 1..count - 1 {
            if split > 3 || count - split - 1 > 3 {
                continue;
            }
            let mut current = 0;
            let mut max = 0;
            let mut complete = true;
            for i in 0..count {
                let slash = i == split;
                let w = if slash { 0.75 * pitch } else { pitch };
                let x = first + (i as f32 - if i > split { 0.25 } else { 0. }) * pitch + w / 2.;
                let Some(digit) = self.glyph(x, (top + bottom) as f32 * 0.5, w, height, slash)
                else {
                    complete = false;
                    break;
                };
                if i < split {
                    current = current * 10 + digit;
                }
                if i > split {
                    max = max * 10 + digit;
                }
                if (i == 0 && split > 1 || i == split + 1) && digit == 0 {
                    complete = false;
                    break;
                }
            }
            if complete && matches!(max, 7 | 10 | 126) && current <= max {
                if value.is_some() {
                    return None;
                }
                value = Some(current);
            }
        }
        value
    }

    fn glyph(&self, x: f32, y: f32, w: f32, h: f32, slash: bool) -> Option<u32> {
        let mut scores = [0f32; 11];
        let mut patch = [0u8; 160];
        for dy in [-0.5, 0., 0.5] {
            for dx in [-1.5, -0.75, 0., 0.75, 1.5] {
                for (i, v) in patch.iter_mut().enumerate() {
                    let u = (x + dx + ((i % 10) as f32 - 4.5) * w / 10.) as i32;
                    let v0 = (y + dy + ((i / 10) as f32 - 7.5) * h / 16.) as i32;
                    let [r, g, b] = self.0.color(u, v0);
                    *v = (r - b).min(g * 2).max(0) as u8;
                }
                for (score, mask) in scores.iter_mut().zip(GLYPHS.chunks_exact(160)) {
                    *score = score.max(correlation(mask, &patch).unwrap_or(0.));
                }
            }
        }
        let (id, &best) = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))?;
        scores[id] = 0.;
        let runner = scores.into_iter().fold(0., f32::max);
        ((id == 10) == slash && best >= 0.68 && best - runner >= 0.08).then_some(id as u32)
    }

    // The counter is a separate, larger typeface. Require the entire red
    // loop for zero. A single available point has a gold stem and both serifs.
    pub(super) fn points(&self) -> Option<u32> {
        let [l, t, r, b] = self.strokes([1406, 211, 34, 34], true)?;
        let s = self.0.height as f32 / 1152.;
        let width = (r - l) as f32 / s;
        let height = (b - t) as f32 / s;
        if !(20.0..=25.).contains(&height) || !(8.0..=17.).contains(&width) {
            return None;
        }
        let mut rows = [[false; 12]; 20];
        let mut red = 0;
        let mut gold = 0;
        for (j, row) in rows.iter_mut().enumerate() {
            for (i, cell) in row.iter_mut().enumerate() {
                let x = l + (2 * i as i32 + 1) * (r - l) / 24;
                let y = t + (2 * j as i32 + 1) * (b - t) / 40;
                let [rr, g, bb] = self.0.color(x, y);
                *cell = rr - bb > 34;
                red += i32::from(*cell && rr - g > rr / 2);
                gold += i32::from(*cell && g > rr / 2);
            }
        }
        let hits = |n: usize, a: usize, b: usize| rows[n][a..b].iter().filter(|&&v| v).count();
        let cap = |n| hits(n, 4, 8) >= 3;
        if red > 90
            && gold < 8
            && width >= 13.
            && (0..3).any(cap)
            && (17..20).any(cap)
            && (4..16)
                .filter(|&j| hits(j, 0, 4) >= 2 && hits(j, 8, 12) >= 2 && hits(j, 5, 7) == 0)
                .count()
                >= 10
        {
            return Some(0);
        }
        if gold > 62
            && red < 8
            && width <= 13.
            && (0..5).any(|j| hits(j, 0, 4) >= 2 && hits(j, 4, 8) >= 3)
            && (17..20).any(|j| hits(j, 0, 12) >= 8)
            && (5..17).all(|j| hits(j, 4, 8) >= 3 && hits(j, 0, 2) + hits(j, 10, 12) == 0)
        {
            return Some(1);
        }
        None
    }
}
