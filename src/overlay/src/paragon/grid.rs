//! Sample only the visible playfield. Measure grid pitch, seams and gate evidence
//! before the guide can contribute any board or connection hypothesis.
use super::{Cell, Field, Frame, Gate, Grid, RIM_REACH};
use std::f32::consts::TAU;

const MAX_PITCH_FRACTION: f32 = 0.103;

pub(crate) fn projection_stride(height: usize) -> usize { (height / 540).max(2) }

pub(crate) fn profile_light(sum: usize) -> f32 { (sum as f32 / 3.0 - 30.0).clamp(0.0, 125.0) }

impl Frame<'_> {
    pub(super) fn cell(&self, x: f32, y: f32, pitch: f32, field: Field) -> Option<Cell> {
        let reach = pitch * 0.20;
        if !field.covers(x - reach, y - reach, self) || !field.covers(x + reach, y + reach, self)
            || !field.covers(x + reach, y - reach, self)
        {
            return None;
        }
        let mut intensity = 0.0;
        let (mut min, mut max) = (255f32, 0f32);
        let mut blue = 0.0;
        let mut gold = 0.0;
        for row in -2..=2 {
            for col in -2..=2 {
                let px = (x + col as f32 * pitch * 0.078).round() as usize;
                let py = (y + row as f32 * pitch * 0.078).round() as usize;
                let (r, g, b) = self.rgb(px, py);
                let value = (r + g + b) / 3.0;
                intensity += value;
                min = min.min(value);
                max = max.max(value);
                blue += (b - r).max(0.0);
                gold += (g.min(r) - b).max(0.0);
            }
        }
        Some(Cell {
            contrast: max - min,
            presence: ((intensity / 25.0 - 35.0) / 15.0).clamp(-0.70, 1.0),
            blue: (blue / 25.0 - 9.0).clamp(0.0, 35.0) / 35.0,
            gold: (gold / 25.0 - 10.0).clamp(0.0, 40.0) / 40.0,
        })
    }

    fn profiles(&self, field: Field, stride: usize, visible: &impl Fn(f32, f32, f32) -> bool) -> (Vec<f32>, Vec<f32>) {
        let rect = field.clip;
        let w = (rect.w as usize).div_ceil(stride);
        let h = (rect.h as usize).div_ceil(stride);
        let (mut xs, mut ys) = (vec![0.0; w], vec![0.0; h]);
        for (iy, total) in ys.iter_mut().enumerate() {
            let y = rect.y as usize + iy * stride;
            for (ix, sum) in xs.iter_mut().enumerate() {
                let x = rect.x as usize + ix * stride;
                if field.covers(x as f32, y as f32, self) && visible(x as f32, y as f32, 0.0) {
                    let (r, g, b) = self.rgb(x, y);
                    let strength = profile_light((r.min(g.max(b)) + g + b) as usize);
                    *sum += strength;
                    *total += strength;
                }
            }
        }
        (xs, ys)
    }

    pub(super) fn grid(&self, field: Field) -> Option<Grid> {
        self.grid_with_pitch(field, None)
    }

    pub(super) fn grid_with_pitch(&self, field: Field, known: Option<f32>) -> Option<Grid> {
        self.grid_visible(field, known, |_, _, _| true)
    }

    pub(super) fn grid_visible(&self, field: Field, known: Option<f32>, visible: impl Fn(f32, f32, f32) -> bool) -> Option<Grid> {
        // A pan preserves cell spacing. At large zoom five-pixel sampling
        // still gives more than sixteen samples per cell on each axis.
        let stride = if known.is_some() { (self.height / 270).max(2) } else { projection_stride(self.height) };
        let (xs, ys) = self.profiles(field, stride, &visible);
        self.fit_profiles(field, known, visible, stride, xs, ys)
    }

    pub(super) fn projected_grid(
        &self,
        field: Field,
        profile: Option<&crate::capture::panels::Projection>,
    ) -> Option<Grid> {
        let Some(profile) = profile.filter(|p| p.field == field) else {
            return self.grid(field);
        };
        crate::telemetry::count("gpu_paragon_used");
        self.fit_profiles(
            field,
            None,
            |_, _, _| true,
            projection_stride(self.height),
            profile.columns.clone(),
            profile.rows.clone(),
        )
    }

    #[cfg(test)]
    pub(crate) fn validate_projection(
        &self,
        field: Field,
        profile: &crate::capture::panels::Projection,
    ) -> (usize, usize, f32) {
        let (x, y) = self.profiles(field, projection_stride(self.height), &|_, _, _| true);
        assert_eq!((&x, &y), (&profile.columns, &profile.rows));
        let pose = |g: Grid| (g.x, g.y, g.pitch, g.rows, g.cols);
        let cpu = self.grid(field).map(pose);
        let gpu = self.projected_grid(field, Some(profile)).map(pose);
        assert_eq!(cpu, gpu);
        (x.len(), y.len(), gpu.map_or(0., |g| g.2))
    }

    #[cfg(test)]
    pub(crate) fn time_projection(
        &self,
        field: Field,
        gpu: Option<&crate::capture::panels::Projection>,
    ) {
        let profiles = match gpu {
            Some(g) => (g.columns.clone(), g.rows.clone()),
            None => self.profiles(field, projection_stride(self.height), &|_, _, _| true),
        };
        std::hint::black_box(profiles);
    }

    fn fit_profiles(&self, field: Field, known: Option<f32>, visible: impl Fn(f32,f32,f32) -> bool, stride: usize, mut xs: Vec<f32>, mut ys: Vec<f32>) -> Option<Grid> {
        let size = self.height as f32;
        let radius = (size * 0.047 / stride as f32).round() as usize;
        taper(&mut xs, radius);
        taper(&mut ys, radius);
        let nx = xs.iter().map(|v| v.abs()).sum::<f32>().max(1.0);
        let ny = ys.iter().map(|v| v.abs()).sum::<f32>().max(1.0);
        let evaluate = |step| {
            let advance = TAU * stride as f32 / step;
            let (ax, px) = periodic(&xs, advance);
            let (ay, py) = periodic(&ys, advance);
            let (ax, ay) = (ax / nx, ay / ny);
            (ax + ay + ax.min(ay) * 0.4, ax.min(ay), px, py)
        };
        let pitch = known.unwrap_or_else(|| search_pitch(size, |step| evaluate(step).0));
        let (strength, weakest, px, py) = evaluate(pitch);
        if weakest < 0.12 || strength < 0.60 {
            return None;
        }

        let rect = field.clip;
        let x = rect.x as f32 + (px * pitch / TAU).rem_euclid(pitch);
        let y = rect.y as f32 + (py * pitch / TAU).rem_euclid(pitch);
        Some(self.sample_grid(field, (x, y), pitch, visible))
    }

    // Dimmed node rims can produce two intensity peaks per cell. Keep the
    // observed gate on the lattice and sample the original pixels at full pitch.
    pub(super) fn picker_double_pitch(&self, field: Field, grid: &Grid, col: i32, row: i32) -> Option<Grid> {
        let pitch = grid.pitch * 2.;
        let center = grid.point(col, row);
        if pitch > self.height as f32 * MAX_PITCH_FRACTION
            || self.gate(center, pitch, field) != Gate::Active
            || !self.shows_rim(center.0, center.1, pitch, true, field)
        {
            return None;
        }
        let origin = grid.point(col.rem_euclid(2), row.rem_euclid(2));
        Some(self.sample_grid(field, origin, pitch, |_, _, _| true))
    }

    fn sample_grid(&self, field: Field, (x, y): (f32, f32), pitch: f32,
                   visible: impl Fn(f32, f32, f32) -> bool) -> Grid {
        let rect = field.clip;
        let cols = ((rect.x + rect.w) as f32 - x).div_euclid(pitch) as usize + 1;
        let rows = ((rect.y + rect.h) as f32 - y).div_euclid(pitch) as usize + 1;
        let mut cells = Vec::with_capacity(cols * rows);
        for row in 0..rows {
            for col in 0..cols {
                let (cx, cy) = (x + col as f32 * pitch, y + row as f32 * pitch);
                cells.push(if visible(cx, cy, pitch * 0.44) { self.cell(cx, cy, pitch, field) } else { None });
            }
        }
        Grid { x, y, pitch, cols, rows, cells }
    }

    pub(super) fn seam(&self, field: Field, anchor: f32, pitch: f32, count: usize, vertical: bool) -> Option<i32> {
        let (along_start, along_end, edge_start, edge_end) = if vertical {
            (field.clip.y, field.clip.y + field.clip.h, field.clip.x, field.clip.x + field.clip.w)
        } else {
            (field.clip.x, field.clip.x + field.clip.w, field.clip.y, field.clip.y + field.clip.h)
        };
        let mut best = (0, 0);
        let reach = (pitch * 0.09).ceil() as i32;
        for i in 0..=count as i32 {
            let position = (anchor + (i as f32 - 0.5) * pitch).round() as i32;
            if position - reach < edge_start || position + reach >= edge_end {
                continue;
            }
            let mut red = 0;
            for along in (along_start..along_end).step_by(5) {
                let is_red = (-reach..=reach).step_by(2).any(|delta| {
                    let across = position + delta;
                    let (x, y) = if vertical { (across, along) } else { (along, across) };
                    let (r, g, b) = self.rgb(x as usize, y as usize);
                    r > 70.0 && r - g.max(b) > 38.0
                });
                red += i32::from(is_red);
            }
            if red > best.0 {
                best = (red, i);
            }
        }
        (best.0 * 5 > (along_end - along_start) / 6 && best.0 >= 18).then_some(best.1)
    }

    pub(super) fn shows_rim(&self, x: f32, y: f32, pitch: f32, gate: bool, field: Field) -> bool {
        const DIRECTIONS: [(f32, f32); 8] = [
            (1.0, 0.0), (0.92388, 0.38268), (std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2),
            (0.38268, 0.92388), (0.0, 1.0), (-0.38268, 0.92388),
            (-std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2), (-0.92388, 0.38268),
        ];
        let (mut visible, mut edges) = (0, 0);
        for sign in [-1.0, 1.0] {
            for (dx, dy) in DIRECTIONS {
                let stretch = if gate { 1.0 / (dx.abs() + dy.abs()) } else { 1.0 };
                let ray = pitch * stretch * sign;
                let (inner, spacing) = if gate { (0.31, 0.036) } else { (0.28, 0.03) };
                let end = inner + 7.0 * spacing;
                if !field.covers(x + dx * ray * end, y + dy * ray * end, self) {
                    continue;
                }
                visible += 1;
                let profile: [f32; 8] = std::array::from_fn(|i| {
                    let radius = ray * (inner + i as f32 * spacing);
                    let (r, g, b) = self.rgb((x + dx * radius) as usize, (y + dy * radius) as usize);
                    r.max(g).max(b)
                });
                if profile.windows(3).any(|s| s[1] - (s[0] + s[2]) * 0.5 >= 8.0) {
                    edges += 1;
                }
            }
        }
        visible >= 8 && edges * 2 >= visible
    }

    pub(super) fn gate(&self, (x, y): (f32, f32), pitch: f32, field: Field) -> Gate {
        let reach = pitch * RIM_REACH;
        if ![-reach, reach].into_iter().all(|dx| {
            [-reach, reach].into_iter().all(|dy| field.covers(x + dx, y + dy, self))
        }) {
            return Gate::Unknown;
        }
        let sample = |dx: f32, dy: f32| {
            self.rgb((x + dx * pitch).round() as usize, (y + dy * pitch).round() as usize)
        };
        let (mut light, mut dark, mut neutral) = (0, 0, 0);
        for row in -4..=4 {
            for col in -4..=4 {
                let (r, g, b) = sample(col as f32 * 0.045, row as f32 * 0.045);
                light += usize::from(r.min(g).min(b) > 65.0);
                dark += usize::from(r.max(g).max(b) < 47.0);
                neutral += usize::from(r.min(g).min(b) > 46.0);
            }
        }
        if light <= 1 && neutral <= 8 {
            return Gate::Empty;
        }
        if light < 12 || dark < 4 {
            return Gate::Unknown;
        }

        // Allocated gates have a red diamond rim. Sample the sloping edges
        // away from the sparks and the red seam perpendicular to the gate.
        let red_edges = [-1.0, 1.0]
            .into_iter()
            .flat_map(|dx| [-1.0, 1.0].into_iter().map(move |dy| (dx, dy)))
            .filter(|&(dx, dy)| {
                [0.14, 0.18, 0.22, 0.26, 0.30]
                    .into_iter()
                    .filter(|&offset| {
                        [0.39, 0.43, 0.47].into_iter().any(|radius| {
                            let (r, g, b) = sample(dx * offset, dy * (radius - offset));
                            r > 60.0 && r - g.max(b) > 32.0
                        })
                    })
                    .count() >= 2
            })
            .count();
        match red_edges {
            0..=1 if light >= 17 || self.shows_rim(x, y, pitch, true, field) => Gate::Inactive,
            3.. => Gate::Active,
            _ => Gate::Unknown,
        }
    }
}

fn taper(profile: &mut [f32], radius: usize) {
    let mut sums = Vec::with_capacity(profile.len() + 1);
    sums.push(0.0);
    for &value in profile.iter() {
        sums.push(sums.last().unwrap() + value);
    }
    let len = profile.len();
    for (i, value) in profile.iter_mut().enumerate() {
        let lo = i.saturating_sub(radius);
        let hi = (i + radius + 1).min(len);
        *value = (*value - (sums[hi] - sums[lo]) / (hi - lo) as f32)
            * (0.5 - 0.5 * (TAU * i as f32 / len as f32).cos());
    }
}

fn search_pitch(size: f32, evaluate: impl Fn(f32) -> f32) -> f32 {
    let minimum = size * 0.018;
    let maximum = size * MAX_PITCH_FRACTION;
    let mut best = (0.0, minimum);
    let step_origin = size * 0.029;
    let coarse_step = 0.35;
    let first = ((minimum - step_origin) / coarse_step).floor() as i32;
    let last = ((maximum - step_origin) / coarse_step).ceil() as i32;
    for i in first..=last {
        let step = step_origin + i as f32 * coarse_step;
        let score = evaluate(step);
        if score > best.0 {
            best = (score, step);
        }
    }
    let initial = best.1;
    for i in -8..=8 {
        let step = initial + i as f32 * 0.045;
        let score = evaluate(step);
        if score > best.0 {
            best = (score, step);
        }
    }
    best.1
}

fn periodic(profile: &[f32], advance: f32) -> (f32, f32) {
    let (s, c) = advance.sin_cos();
    let (mut x, mut y) = (1.0, 0.0);
    let (mut re, mut im) = (0.0, 0.0);
    for &value in profile {
        re += value * x;
        im += value * y;
        (x, y) = (c * x - s * y, s * x + c * y);
    }
    (re.hypot(im), im.atan2(re))
}
