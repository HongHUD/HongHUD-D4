//! Find 8-connected runs in the valid portion of a GPU probability plane.
//! Each word carries 32 horizontal decisions, without a byte-wide copy.
use super::super::{text_box, RectI, Result};

#[derive(Default)]
pub(in crate::native_ocr) struct Regions {
    mask: Vec<u32>,
    todo: Vec<Span>,
}

#[derive(Clone, Copy)]
struct Span {
    row: usize,
    start: usize,
    end: usize,
}

// Hardware sizes are multiples of 32. Read exactly one complete word at
// a time and reject infinities and NaNs in the same pass as thresholding.
#[target_feature(enable = "avx2")]
fn threshold_avx2(data: &[f32], words: &mut [u32]) -> bool {
    use std::arch::x86_64::*;
    let limit = _mm256_set1_ps(0.3);
    let sign = _mm256_set1_ps(-0.0);
    let mut max = _mm256_setzero_si256();
    for (chunk, word) in data.chunks_exact(32).zip(words) {
        let mut bits = 0;
        for i in 0..4 {
            // SAFETY: 8*i+8 <= 32 floats, unaligned loads are supported.
            let v = unsafe { _mm256_loadu_ps(chunk.as_ptr().add(8 * i)) };
            max = _mm256_max_epi32(max, _mm256_castps_si256(_mm256_andnot_ps(sign, v)));
            bits |= (_mm256_movemask_ps(_mm256_cmp_ps::<_CMP_GT_OQ>(v, limit)) as u32) << (i * 8);
        }
        *word = bits;
    }
    let invalid = _mm256_cmpgt_epi32(max, _mm256_set1_epi32(f32::MAX.to_bits() as i32));
    _mm256_testz_si256(invalid, invalid) == 1
}

fn threshold(map: &[f32], mask: &mut [u32]) -> Result<()> {
    if std::is_x86_feature_detected!("avx2") {
        // SAFETY: checked instruction support, exact chunks handled inside.
        if !unsafe { threshold_avx2(map, mask) } {
            return Err("nonfinite detector map".into());
        }
    } else {
        for (chunk, word) in map.chunks_exact(32).zip(mask) {
            let mut bits = 0;
            for (i, &v) in chunk.iter().enumerate() {
                if !v.is_finite() {
                    return Err("nonfinite detector map".into());
                }
                bits |= u32::from(v > 0.3) << i;
            }
            *word = bits;
        }
    }
    Ok(())
}

// Remove one horizontal run. The two neighbouring rows can have a
// longer run extending beyond either side of the current search interval.
fn take(row: &mut [u32], word: usize, bit: usize) -> (usize, usize) {
    debug_assert!(row[word] & (1 << bit) != 0);
    let mut last = word;
    let low = u32::MAX >> (31 - bit);
    let high = u32::MAX << bit;
    let start = if row[word] & low == low {
        let mut first = word;
        while first > 0 && row[first - 1] == u32::MAX {
            first -= 1;
        }
        let extra = if first == 0 {
            0
        } else {
            row[first - 1].leading_ones() as usize
        };
        first * 32 - extra
    } else {
        32 * (word + 1) - (!row[word] & low).leading_zeros() as usize
    };
    let end = if row[word] & high == high {
        while last + 1 < row.len() && row[last + 1] == u32::MAX {
            last += 1;
        }
        let extra = if last + 1 == row.len() {
            0
        } else {
            row[last + 1].trailing_ones() as usize
        };
        32 * (last + 1) + extra - 1
    } else {
        32 * word + (!row[word] & high).trailing_zeros() as usize - 1
    };
    let left = start / 32;
    let right = end / 32;
    let clear_left = u32::MAX << (start % 32);
    let clear_right = u32::MAX >> (31 - end % 32);
    if left == right {
        row[left] &= !(clear_left & clear_right);
    } else {
        row[left] &= !clear_left;
        row[right] &= !clear_right;
        row[left + 1..right].fill(0);
    }
    (start, end)
}

impl Regions {
    pub(in crate::native_ocr) fn locate(
        &mut self,
        map: &[f32],
        (w, h): (usize, usize),
        (ow, oh): (usize, usize),
        boxes: &mut Vec<RectI>,
    ) -> Result<()> {
        if w % 32 != 0 || w == 0 || h == 0 || w * h != map.len() {
            return Err("unsupported detector mask size".into());
        }
        let stride = w / 32;
        self.mask.resize(stride * h, 0);
        threshold(map, &mut self.mask)?;
        self.todo.clear();
        boxes.clear();
        for seed in 0..self.mask.len() {
            while self.mask[seed] != 0 {
                let y = seed / stride;
                let row = &mut self.mask[y * stride..(y + 1) * stride];
                let word = seed % stride;
                let (mut l, mut r) = take(row, word, row[word].trailing_zeros() as usize);
                let (mut t, mut b) = (y, y);
                self.todo.push(Span {
                    row: y,
                    start: l,
                    end: r,
                });
                while let Some(Span { row: y, start, end }) = self.todo.pop() {
                    let from = start.saturating_sub(1);
                    let to = (end + 1).min(w - 1);
                    for other in [y.wrapping_sub(1), y + 1] {
                        if other >= h {
                            continue;
                        }
                        let row = &mut self.mask[other * stride..(other + 1) * stride];
                        let mut i = from / 32;
                        while i <= to / 32 {
                            let mut bits = row[i];
                            if i == from / 32 {
                                bits &= u32::MAX << (from % 32);
                            }
                            if i == to / 32 {
                                bits &= u32::MAX >> (31 - to % 32);
                            }
                            if bits == 0 {
                                i += 1;
                                continue;
                            }
                            let (a, z) = take(row, i, bits.trailing_zeros() as usize);
                            l = l.min(a);
                            r = r.max(z);
                            t = t.min(other);
                            b = b.max(other);
                            self.todo.push(Span {
                                row: other,
                                start: a,
                                end: z,
                            });
                            i = z / 32;
                        }
                    }
                }
                text_box(map, w, (w, h), (ow, oh), [l, r, t, b], boxes);
            }
        }
        Ok(())
    }
}
