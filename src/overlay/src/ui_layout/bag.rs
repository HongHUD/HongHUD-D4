//! Inventory_Icon_Tabs is right anchored even when the other panel moves.
//! Find its five emblems together, independently of LB/RB, LT/RT or focus.
use super::{correlation, valid, Frame, TABS};

// Same 1440-high artwork grid as scene-anchors.bin. The middle visible icon
// lies between TabLeft and TabRight. Allow one tab pitch and the panel inset.
const PITCH: f32 = 66.;
const MID: f32 = 215.;
const Y: f32 = 927.;
const MIN_SHIFT: i32 = -8;
const MAX_SHIFT: i32 = 60;
const SIDE: usize = 17;
const AREA: usize = SIDE * SIDE;
const MIN_SCORE: f32 = 0.57;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BagTabs {
    pub shift: f32,
    pub scores: [Option<f32>; 5],
    // One-based position among the five visible icons, not a client tab ID.
    // Two competing red plates cancel the vote. The focus rim has no vote.
    pub selected: Option<u8>,
}

fn inset(index: usize) -> f32 {
    MID + (2. - index as f32) * PITCH
}

fn icon(index: usize) -> &'static [u8] {
    &TABS[index * AREA..][..AREA]
}

const fn sparse_icons() -> [[u8; 64]; 5] {
    let mut result = [[0; 64]; 5];
    let mut i = 0;
    while i < 5 * 64 {
        let j = i % 64;
        result[i / 64][j] = TABS[i / 64 * AREA + (1 + j / 8 * 2) * SIDE + 1 + j % 8 * 2];
        i += 1;
    }
    result
}

impl BagTabs {
    pub(crate) fn mouse_layout(self) -> bool {
        self.shift.abs() < PITCH / 4.
    }

    pub(crate) fn matches_triggers(self, x: f32, (w, h): (usize, usize)) -> bool {
        ((w as f32 - x) * 1440. / h as f32 - MID - self.shift).abs() < PITCH / 8.
    }

    pub(crate) fn locate(f: &Frame<'_>) -> Option<Self> {
        if !valid(f) {
            return None;
        }
        let s = f.height as f32 / 1440.;
        // Each sample is taken from the original client. Precompute the rows
        // and search horizontally with a sparse subset of the same templates.
        let offset = |i: usize| (i as f32 - 8.) * 2.86;
        let rows: [_; SIDE] =
            std::array::from_fn(|i| ((Y + offset(i)) * s).floor() as usize * f.width * 4 + 1);
        // Half a coarse step plus one pixel for truncation at either end.
        let margin = s.ceil() as i32 + 1;
        if (inset(0) + MAX_SHIFT as f32 + 24.) * s + margin as f32 >= f.width as f32 {
            return None;
        }
        let columns = |index, shift: f32| -> [usize; SIDE] {
            let cx = f.width as f32 - (inset(index) + shift) * s;
            std::array::from_fn(|i| (cx + offset(i) * s).floor() as usize * 4)
        };
        const SPARSE: [[u8; 64]; 5] = sparse_icons();
        let mut peaks = [(0., 0u8); ((MAX_SHIFT - MIN_SHIFT) / 2 + 1) as usize];
        for (index, expected) in SPARSE.iter().enumerate() {
            let xs = columns(index, MIN_SHIFT as f32);
            let grid = |i: usize| 1 + 2 * i;
            let origins: [usize; 64] = std::array::from_fn(|j| rows[grid(j / 8)] + xs[grid(j % 8)]);
            for (j, (score, votes)) in peaks.iter_mut().enumerate() {
                let dx = (2. * j as f32 * s).round() as usize * 4;
                let patch = origins.map(|p| f.pixels[p - dx]);
                if let Some(r) = correlation(expected, &patch) {
                    *score += (r - 0.25).max(0.);
                    *votes += u8::from(r >= 0.30);
                }
            }
        }
        // The sparse pass can only nominate a neighbourhood. Use full 17x17
        // correlations and a common position for all five emblems to accept it.
        let mut found = None;
        for _ in 0..2 {
            // A lone symbol also occurs in the skill tree and scenery. Only
            // refine a neighbourhood supported by at least two sparse icons.
            let Some((j, _)) = peaks
                .iter()
                .enumerate()
                .filter(|(_, (score, votes))| *votes >= 2 && *score >= 0.35)
                .max_by(|(_, (a, _)), (_, (b, _))| a.total_cmp(b))
            else {
                break;
            };
            let seed = (MIN_SHIFT + j as i32 * 2) as f32;
            for (i, peak) in peaks.iter_mut().enumerate() {
                if (i.abs_diff(j) as f32 * 2. * s).round() as i32 <= 2 * margin + 1 {
                    *peak = (0., 0);
                }
            }
            let xs: [_; 5] = std::array::from_fn(|i| columns(i, seed));
            let mut best_grid = None;
            let mut rank = (0, 0.);
            for dx in -margin..=margin {
                let scores = std::array::from_fn(|index| {
                    let mut best = None;
                    for dy in -1..=1 {
                        let delta = 4 * (dy as isize * f.width as isize - dx as isize);
                        let mut patch = [0; AREA];
                        for (line, y) in patch.chunks_exact_mut(SIDE).zip(rows) {
                            let start = y.checked_add_signed(delta)?;
                            for (pixel, x) in line.iter_mut().zip(xs[index]) {
                                *pixel = f.pixels[start + x];
                            }
                        }
                        if let Some(value) = correlation(icon(index), &patch) {
                            best = Some(best.map_or(value, |old: f32| old.max(value)));
                        }
                    }
                    best
                });
                let matches = scores.iter().flatten().filter(|&&v| v >= MIN_SCORE).count();
                let quality = (matches, scores.iter().flatten().sum::<f32>());
                if matches >= 2 && quality > rank {
                    rank = quality;
                    best_grid = Some(Self {
                        shift: seed + dx as f32 / s,
                        scores,
                        selected: None,
                    });
                }
            }
            if let Some(grid) = best_grid {
                if found.replace(grid).is_some() {
                    return None; // Two distinct plausible grids.
                }
            }
        }
        let mut tabs = found?;
        let mut active = (0..5).filter(|&i| tabs.selected_plate(f, i));
        let first = active.next();
        if active.next().is_none() {
            tabs.selected = first.map(|i| i as u8 + 1);
        }
        Some(tabs)
    }

    fn selected_plate(self, f: &Frame<'_>, index: usize) -> bool {
        let s = f.height as f32 / 1440.;
        let cx = f.width as f32 - (inset(index) + self.shift) * s;
        // Check both interior rails, keeping the white focus rim and the
        // central symbol out of the comparison. A dimmed red plate still has
        // a strong red component relative to its own luminance.
        [-1., 1.].into_iter().all(|side| {
            let mut red = 0;
            for dx in [18., 20., 22., 24.] {
                let x = (cx + side * dx * s).floor() as usize;
                for row in -4..=4 {
                    let y = ((Y - 2. + row as f32 * 4.) * s).floor() as usize;
                    let k = 4 * (y * f.width + x);
                    let r = f.pixels[k + 2];
                    let excess = r.saturating_sub(f.pixels[k].max(f.pixels[k + 1]));
                    red += usize::from(excess >= 20 && excess >= r / 2);
                }
            }
            red >= 22
        })
    }
}
