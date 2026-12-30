//! Gather offsets for the first convolution. Never read beyond the original
//! packed [n, 3, 48, width] prefix, even in masked or inactive lanes.
use super::buckets::{LARGE, ROWS, SMALL};

#[derive(Default)]
pub(super) struct Phases {
    pub(super) base: Vec<i32>,
    pub(super) dx: Vec<i32>,
    pub(super) phase: Vec<f32>,
}

impl Phases {
    pub(super) fn prepare(&mut self, n: usize, width: usize, cap: usize) -> Option<usize> {
        if !(1..=ROWS).contains(&n)
            || !(SMALL..=cap).contains(&width)
            || cap > LARGE
            || cap % 8 != 0
        {
            return None;
        }
        let valid = n * 3 * 48 * width;
        let half = cap / 2;
        self.base.resize(ROWS * 12 * 24, 0);
        self.dx.resize(12 * half, 0);
        self.phase.resize(12 * half, 0.);
        // For 0 <= c < 12 and 0 <= y < 24 the unscaled row index is
        // <= (n-1)*144 + 2*48 + 46 + 1 = n*144-1. Adding dx <= width-1
        // after scaling gives at most valid-1. All offsets fit in i32.
        for (index, row) in self.base.chunks_exact_mut(24).enumerate() {
            let c = index % 12;
            let b = (index / 12).min(n - 1);
            let start = b * 144 + (c / 4) * 48 + (c / 2) % 2;
            for (y, offset) in row.iter_mut().enumerate() {
                *offset = ((start + 2 * y) * width) as i32;
            }
        }
        // Only the parity of the column changes across the 12 channels.
        for x in 0..cap {
            let j = (x % 2) * half + x / 2;
            self.dx[j] = x.min(width - 1) as i32;
            self.phase[j] = if x < width { 1. } else { 0. };
        }
        for i in 1..6 {
            self.dx.copy_within(..cap, i * cap);
            self.phase.copy_within(..cap, i * cap);
        }
        Some(valid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_ocr::buckets::CAPACITIES;

    #[test]
    fn gather_uses_only_the_original_packed_prefix() {
        let mut indices = Phases::default();
        for cap in CAPACITIES.into_iter().skip(1) {
            for n in [1, 3, ROWS] {
                for width in [SMALL, SMALL + 1, cap - 1, cap] {
                    let valid = indices.prepare(n, width, cap).unwrap();
                    let max_base = *indices.base.iter().max().unwrap() as usize;
                    for c in 0..12 {
                        for x in 0..cap / 2 {
                            let at = c * cap / 2 + x;
                            let col = 2 * x + c % 2;
                            assert_eq!(indices.phase[at] > 0., col < width);
                            let dx = indices.dx[at] as usize;
                            assert_eq!(dx, col.min(width - 1));
                            assert!(max_base + dx < valid);
                        }
                        for b in 0..ROWS {
                            for y in 0..24 {
                                let row = (b.min(n - 1) * 3 + c / 4) * 48 + 2 * y + (c / 2) % 2;
                                assert_eq!(
                                    indices.base[(b * 12 + c) * 24 + y] as usize,
                                    row * width
                                );
                            }
                        }
                    }
                }
            }
            assert_eq!(indices.prepare(1, cap + 1, cap), None);
        }
    }
}
