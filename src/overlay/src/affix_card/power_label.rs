//! A cheap prefilter for the zhCN item power line on a rail candidate.
//! Keep the original green channel here: combat's red vignette and HDR
//! brightness shifts have little effect on the normalized stroke pattern.
use super::RectI;
use std::sync::LazyLock;

const EM: usize = 14;
const WIDTH: usize = 4 * EM;
const MASK: &[u8; WIDTH * EM] = include_bytes!("../../../../data/scene-power-label.bin");
// The power value can have one through four digits. Allow for variation in
// the rail crop, a worn banner and up to two lines of localized item name.
const LEFT: usize = 2 * EM;
const STRIDE: usize = 9 * EM + 2;
const ROWS: usize = 20 * EM;
const SHIFTS: usize = STRIDE - WIDTH - EM + 1;

// Each block supplies the brightest stroke and its neighboring background.
// Evaluate all horizontal offsets together before doing any full correlations.
static PAIRS: LazyLock<Vec<(usize, usize)>> = LazyLock::new(|| {
    let mut pairs = Vec::new();
    for y in (0..EM).step_by(6) {
        for x in (0..WIDTH).step_by(6) {
            let mut dark = y * WIDTH + x;
            let mut light = dark;
            for v in y..(y + 6).min(EM) {
                for u in x..(x + 6).min(WIDTH) {
                    let i = v * WIDTH + u;
                    if MASK[i] > MASK[light] {
                        light = i;
                    }
                    if MASK[i] < MASK[dark] {
                        dark = i;
                    }
                }
            }
            let offset = |i: usize| i / WIDTH * STRIDE + i % WIDTH;
            if MASK[light] - MASK[dark] >= 95 {
                pairs.push((offset(light), offset(dark)));
            }
        }
    }
    pairs
});

pub(super) fn present(frame: &[u8], (w, h): (usize, usize), r: RectI) -> bool {
    if r.x < 0
        || r.y < 0
        || r.w <= 0
        || r.h <= 0
        || h < 240
        || r.x as usize + r.w as usize > w
        || r.y as usize + r.h as usize > h
        || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(frame.len())
    {
        return false;
    }
    let scale = 26. * h as f32 / (1440. * EM as f32);
    let coord = |i: usize| {
        let p = ((i as f32 + 0.5) * scale - 0.5).max(0.);
        (p as usize, p.fract())
    };
    let xs: [_; STRIDE] = std::array::from_fn(|i| coord(LEFT + i));
    if xs[STRIDE - 1].0 + 1 >= r.w as usize {
        return false;
    }
    let mut patch = [0; STRIDE * ROWS];
    let mut rows = 0;
    for (i, line) in patch.chunks_exact_mut(STRIDE).enumerate() {
        let (v, dy) = coord(i);
        if v + 1 >= r.h as usize {
            break;
        }
        let start = 4 * ((r.y as usize + v) * w + r.x as usize) + 1;
        let top = &frame[start..];
        let bottom = &top[4 * w..];
        for (out, &(u, dx)) in line.iter_mut().zip(&xs) {
            let sample = |row: &[u8]| {
                let p = row[4 * u] as f32;
                p + dx * (row[4 * u + 4] as f32 - p)
            };
            let a = sample(top);
            *out = (a + dy * (sample(bottom) - a) + 0.5) as u8;
        }
        rows += 1;
    }
    let probes = PAIRS.as_slice();
    for strip in patch[..rows * STRIDE].windows(STRIDE * EM).step_by(STRIDE) {
        let mut diffs = [0i16; SHIFTS];
        for &(light, dark) in probes {
            let a = &strip[light..light + SHIFTS];
            let b = &strip[dark..dark + SHIFTS];
            for i in 0..SHIFTS {
                diffs[i] += i16::from(a[i]) - i16::from(b[i]);
            }
        }
        for (x, diff) in diffs.into_iter().enumerate() {
            if diff < 16 * probes.len() as i16 {
                continue;
            }
            let mut sample = [0; WIDTH * EM];
            for (out, row) in sample
                .chunks_exact_mut(WIDTH)
                .zip(strip.chunks_exact(STRIDE))
            {
                out.copy_from_slice(&row[x..x + WIDTH]);
            }
            if !crate::ui_layout::correlation(MASK, &sample).is_some_and(|score| score >= 0.39) {
                continue;
            }
            // Crafting text can end with the literal word 物品. Verify both
            // halves independently and require the power line to end here.
            let mut tail = (u8::MAX, u8::MIN);
            for row in strip.chunks_exact(STRIDE) {
                for &p in &row[x + WIDTH + 2..x + WIDTH + 11] {
                    tail = (tail.0.min(p), tail.1.max(p));
                }
            }
            if tail.1 - tail.0 <= 88 && complete_label(&sample) {
                return true;
            }
        }
    }
    false
}

fn complete_label(sample: &[u8; WIDTH * EM]) -> bool {
    const HALF: usize = WIDTH / 2;
    [0, HALF].into_iter().all(|x| {
        let extract = |img: &[u8]| -> [u8; HALF * EM] {
            std::array::from_fn(|i| img[i / HALF * WIDTH + x + i % HALF])
        };
        crate::ui_layout::correlation(&extract(MASK), &extract(sample))
            .is_some_and(|score| score >= 0.25)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn item_or_power_alone_is_not_an_item_power_label() {
        assert!(complete_label(MASK));
        for start in [0, WIDTH / 2] {
            let mut partial = *MASK;
            for row in partial.chunks_exact_mut(WIDTH) {
                row[start..start + WIDTH / 2].fill(55);
            }
            assert!(!complete_label(&partial));
        }
    }
}
