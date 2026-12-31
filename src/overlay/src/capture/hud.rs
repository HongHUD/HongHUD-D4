//! Native HUD masks. Only the artwork is resampled on the host. Frame pixels
//! and all candidate scores stay on the capture device until the final read.
use image::{GrayAlphaImage, LumaA};
use std::sync::LazyLock;

static ART: LazyLock<[GrayAlphaImage; 9]> = LazyLock::new(|| {
    let mut data = include_bytes!("../../../../data/scene-hud.pack").as_slice();
    std::array::from_fn(|_| {
        let n = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        let (png, rest) = data[4..].split_at(n);
        data = rest;
        image::load_from_memory(png)
            .expect("native HUD mask")
            .into_luma_alpha8()
    })
});

// PlayerAlternate (48932), in 1200-high local units relative to bottom
// center. FortifiedBase covers the healthy frame. The last two entries
// are the skill frame and its vertical separator, relative to their centers.
const PARTS: [[i32; 4]; 11] = [
    [-500, -207, 220, 215],
    [277, -207, 220, 215],
    [-329, -179, 186, 140],
    [124, -204, 230, 170],
    [-518, -237, 256, 255],
    [0, -131, 65, 87],
    [0, -132, 10, 94],
    // PlayerLeft inherits Template_ActionBar. SkillBarContainer starts at
    // 390, its 415-unit stack is centered at 597.5. nBottom is -10 vs -8.
    // Store the globes and unmirrored demon relative to this stack too.
    [47 - 598, -343, 247, 243],
    [202 - 598, -198, 182, 193],
    [30 - 598, -185, 215, 155],
    [22 - 598, -364, 285, 285],
];

// A stretched control's endpoints may round independently. Test the adjacent
// integer widths/heights, most likely first. No frame pixels are resampled.
pub(super) fn extents(units: i32, height: i32) -> [i32; 2] {
    let n = units * height;
    let near = (n + 600) / 1200;
    [near, n / 1200 + (n + 1199) / 1200 - near]
}

// Use the same bilinear footprint as image::interpolate_bilinear. The
// per-axis coordinates repeat for every row and every column. Compile them
// only when the client size changes and test the alpha before the luma.
#[derive(Clone, Copy)]
struct Axis {
    lo: usize,
    hi: usize,
    a: f32,
    b: f32,
}
impl Axis {
    fn new(i: i32, len: i32, extent: u32) -> Self {
        let t =
            ((i as f32 + 0.5) * extent as f32 / len as f32 - 0.5).clamp(0., (extent - 1) as f32);
        let lo = t as usize;
        Self {
            lo,
            hi: (lo + 1).min(extent as usize - 1),
            a: (lo + 1) as f32 - t,
            b: t - lo as f32,
        }
    }
}
fn opaque_luma(src: &GrayAlphaImage, x: Axis, y: Axis) -> Option<u32> {
    let pitch = src.width() as usize;
    let pixels = src.as_raw();
    let value = |c: usize| {
        let get = |i: usize, j: usize| pixels[(j * pitch + i) * 2 + c] as f32;
        (x.a * y.a * get(x.lo, y.lo)
            + x.a * y.b * get(x.lo, y.hi)
            + x.b * y.a * get(x.hi, y.lo)
            + x.b * y.b * get(x.hi, y.hi))
        .round() as u32
    };
    (value(1) > 246).then(|| value(0))
}

fn fixed(index: usize, x: f32, y: f32) -> bool {
    match index {
        0 => x < 0.57 && y > 0.07 && y < 0.93,
        1 => x > 0.46 && (x - 0.5).powi(2) + ((y - 0.5) * 0.982).powi(2) > 0.38 * 0.38,
        2 => x > 0.10 && x < 0.62 && y > 0.34 && y < 0.77,
        3 => x > 0.39 && x < 0.72 && y > 0.36 && y < 0.80,
        5 => x < 0.57 && y > 0.07 && y < 0.90,
        6 => y < 0.20 || y > 0.80,
        7 => true,
        8 => x > 0.35 && y > 0.12,
        _ => false,
    }
}

fn xy(x: i32, y: i32) -> u32 {
    (x as u32 & 65535) | ((y as u32) << 16)
}

fn append_masks(height: i32, words: &mut Vec<u32>, parts: std::ops::Range<usize>) {
    let scale = |v: i32| (v as f32 * height as f32 / 1200.).round() as i32;
    for part in parts {
        let [x0, y0, width, depth] = PARTS[part];
        let index = [0, 1, 2, 3, 5, 6, 7, 0, 8, 2, 5][part];
        let rail = matches!(index, 6 | 7);
        let base = 448 + 8 * part + if part >= 5 { 8 } else { 0 };
        let widths = extents(width, height);
        let heights = extents(depth, height);
        for variant in 0..4 {
            let w = widths[variant & 1];
            let h = heights[variant >> 1];
            if variant & 1 != 0 && w == widths[0] || variant >= 2 && h == heights[0] {
                continue;
            }
            let left = if rail { -w / 2 } else { scale(x0) };
            let top = scale(y0);
            let src = &ART[index];
            let columns = (0..w)
                .map(|x| {
                    // The shared demon atlas entry is mirrored for PlayerAlternate.
                    Axis::new(if part == 9 { w - 1 - x } else { x }, w, src.width())
                })
                .collect::<Vec<_>>();
            let mut mask = Vec::new();
            for y in 0..h {
                let row = Axis::new(y, h, src.height());
                for x in 0..w {
                    if !fixed(
                        index,
                        (x as f32 + 0.5) / w as f32,
                        (y as f32 + 0.5) / h as f32,
                    ) {
                        continue;
                    }
                    if let Some(gray) = opaque_luma(src, columns[x as usize], row) {
                        mask.push([xy(left + x, top + y), gray]);
                    }
                }
            }
            let count = mask.len().min(match index {
                7 => 128,
                // Slot bounds are returned to callers. Keep the whole opaque
                // border at common scales, without unbounded work on large clients.
                6 => 1280,
                _ => 768,
            });
            let header = base + 2 * variant;
            let stats = words.len();
            words.extend([0; 4]);
            words[header] = words.len() as u32;
            words[header + 1] = count as u32;
            let (mut l, mut t, mut r, mut b) = (w + left, h + top, left, top);
            let (mut sum, mut squared) = (0, 0);
            for j in 0..count {
                let [pos, v] = mask[(2 * j + 1) * mask.len() / (2 * count)];
                let (x, y) = (pos as i16 as i32, (pos >> 16) as i16 as i32);
                l = l.min(x);
                t = t.min(y);
                r = r.max(x + 1);
                b = b.max(y + 1);
                sum += v;
                squared += v * v;
                words.extend([pos, v]);
            }
            words[stats..stats + 4].copy_from_slice(&[xy(l, t), xy(r, b), sum, squared]);
        }
    }
}

// Headers 448..487: five parts, four sizes per part. 488..495: four
// parchment edges. 496..511: skill frames and dividers. 512..543: PlayerLeft. Each stores
// signed client offsets and reference luma. Zero count skips a duplicate.
pub(super) fn append(height: usize, words: &mut Vec<u32>) {
    let height = height as i32;
    if height < 360 {
        return;
    }
    let scale = |v: i32| (v as f32 * height as f32 / 1200.).round() as i32;
    append_masks(height, words, 0..PARTS.len());
    // Along each edge, remove the local background independently for each
    // normal. The parchment darkens the terrain, hence the reversed polarity.
    // Minimap 4016: 390 x 300 with 27-unit insets. Use the stack's Y
    // only as a starting point for the local edge search.
    let (w, h, left, top) = (scale(336), scale(246), scale(-355), scale(46));
    for edge in 0..4 {
        let (length, depth) = if edge < 2 { (w, h) } else { (h, w) };
        let depth = (depth as f32 * 0.065).round() as i32;
        let start = words.len();
        words[488 + 2 * edge] = start as u32;
        words[489 + 2 * edge] = depth as u32;
        for lane in 0..128 {
            let u = 14 + (length - 28) * (2 * lane + 1) / 256;
            let mut column = Vec::new();
            for d in 0..depth {
                let (x, y) = match edge {
                    0 => (u, d),
                    1 => (u, h - 1 - d),
                    2 => (d, u),
                    _ => (w - 1 - d, u),
                };
                let src = &ART[4];
                let axis = |i: i32, len: i32, n: u32| {
                    ((i as f32 + 0.5) * n as f32 / len as f32 - 0.5).clamp(0., (n - 1u32) as f32)
                };
                let LumaA([l, a]) = image::imageops::interpolate_bilinear(
                    src,
                    axis(x, w, src.width()),
                    axis(y, h, src.height()),
                )
                .unwrap();
                if a > 220 {
                    column.push((xy(left + x, top + y), l as f32));
                }
            }
            let avg = column.iter().map(|v| v.1).sum::<f32>() / column.len().max(1) as f32;
            let norm = column
                .iter()
                .map(|v| (v.1 - avg).powi(2))
                .sum::<f32>()
                .sqrt()
                .max(12.);
            let offset = words.len();
            words.push(column.len() as u32);
            for (pos, l) in column {
                words.extend([pos, ((avg - l) / norm).to_bits()]);
            }
            words.resize(offset + 1 + depth as usize * 2, 0);
        }
    }
}

// CPU reference for GPU replay checks. Compile each mask
// to byte offsets once per client size. Checked half-open bounds apply to
// every pixel in the mask, not just its centre. Never cache a frame verdict.
#[cfg(test)]
struct Pattern {
    limits: [i32; 4],
    points: Vec<(isize, i32)>,
    probe: [(isize, i32); 32],
    probe_variance: i32,
    sum: i64,
    variance: i64,
    variant: usize,
}
#[cfg(test)]
impl Pattern {
    fn compile(words: &[u32], width: usize, base: usize, variant: usize) -> Option<Self> {
        let k = base + 2 * variant;
        let start = words[k] as usize;
        let n = words[k + 1] as usize;
        if n < 24 {
            return None;
        }
        let pair = |p: u32| (p as i16 as i32, (p >> 16) as i16 as i32);
        let (l, t) = pair(words[start - 4]);
        let (r, b) = pair(words[start - 3]);
        let sum = words[start - 2] as i64;
        let variance = n as i64 * words[start - 1] as i64 - sum * sum;
        if variance <= 0 {
            return None;
        }
        let points: Vec<_> = words[start..start + 2 * n]
            .chunks_exact(2)
            .map(|p| {
                let (x, y) = pair(p[0]);
                (y as isize * width as isize + x as isize, p[1] as i32)
            })
            .collect();
        let probe = std::array::from_fn(|i| points[(2 * i + 1) * n / 64]);
        // Centre the probe once. The dot product then needs no per-position
        // template sums. Products fit in i32 for 32 eight-bit samples.
        let total = probe.iter().map(|p| p.1).sum::<i32>();
        let probe_variance = 32 * probe.iter().map(|p| p.1 * p.1).sum::<i32>() - total * total;
        let probe = probe.map(|(d, t)| (d, 32 * t - total));
        Some(Self {
            probe_variance,
            limits: [l, t, r, b],
            probe,
            points,
            sum,
            variance,
            variant,
        })
    }
    // Translate all horizontal candidates together. One contiguous read per
    // template point gives LLVM independent lanes and one bounds check.
    fn row<const N: usize>(
        &self,
        pixels: &[u8],
        width: usize,
        height: usize,
        x: i32,
        y: i32,
        scores: &mut [(f64, usize); N],
    ) {
        let [l, t, r, b] = self.limits;
        if y + t < 0 || y + b > height as i32 || x + l < 0 || x + N as i32 - 1 + r > width as i32 {
            return;
        }
        let base = y as isize * width as isize + x as isize;
        let (mut a, mut aa, mut dot) = ([0; N], [0; N], [0; N]);
        for &(d, t) in &self.probe {
            let start = (base + d) as usize;
            let line = &pixels[start..start + N];
            for i in 0..N {
                let l = i32::from(line[i]);
                a[i] += l;
                aa[i] += l * l;
                dot[i] += l * t;
            }
        }
        for i in 0..N {
            if dot[i] > 0
                && (dot[i] as f64).powi(2)
                    >= 0.09 * (32 * aa[i] - a[i] * a[i]) as f64 * self.probe_variance as f64
            {
                let s = self.dense(pixels, base + i as isize);
                if s >= scores[i].0 {
                    scores[i] = (s, self.variant);
                }
            }
        }
    }
    fn dense(&self, pixels: &[u8], base: isize) -> f64 {
        let (mut a, mut aa, mut ab) = (0, 0, 0);
        for &(d, t) in &self.points {
            let l = i32::from(pixels[(base + d) as usize]);
            a += l;
            aa += l * l;
            ab += l * t;
        }
        let n = self.points.len() as i64;
        let norm = (n * aa as i64 - i64::from(a).pow(2)) as f64 * self.variance as f64;
        if norm <= 0. {
            return 0.;
        }
        (n * ab as i64 - a as i64 * self.sum) as f64 / norm.sqrt()
    }
}

#[cfg(test)]
pub(crate) fn locate_bar(pixels: &[u8], width: usize, height: usize) -> Option<super::BarPose> {
    use std::cell::RefCell;
    #[derive(Default)]
    struct Cache {
        size: [usize; 2],
        parts: [Vec<Pattern>; 2],
        luma: Vec<u8>,
    }
    thread_local! {static MASKS:RefCell<Cache>=RefCell::default();}
    if !(540..=16384).contains(&height)
        || width < height
        || width > 16384
        || width.checked_mul(height)?.checked_mul(4)? != pixels.len()
    {
        return None;
    }
    // Reserve the envelope of all searched slot and divider positions.
    // Slot centres are at most 175 units from the origin, half a slot is
    // 32.5. Dividers span y = [-132,-38). Allow both translation searches
    // and one pixel of endpoint rounding. Recompute luminance on every call.
    let scaled = |u: usize| (u * height).div_ceil(1200);
    let radius = scaled(208) + 4 + 2 + 1;
    let pitch = 2 * radius + 1;
    let top = scaled(132) + 3 + 2 + 1;
    let depth = top - (38 * height / 1200) + 3 + 2 + 1;
    MASKS.with_borrow_mut(|cache| {
        if cache.size != [width, height] {
            let mut words = vec![0; 512];
            append_masks(height as i32, &mut words, 5..7);
            cache.parts = std::array::from_fn(|i| {
                (0..4)
                    .filter_map(|v| Pattern::compile(&words, pitch, 496 + 8 * i, v))
                    .collect()
            });
            cache.size = [width, height];
        }
        let mut search = |x: i32, y: i32, left: bool| {
            let x0 = (x as usize).checked_sub(radius)?;
            let y0 = (y as usize).checked_sub(top)?;
            if x0 + pitch > width || y0 + depth > height {
                return None;
            }
            let band = &mut cache.luma;
            band.resize(pitch * depth, 0);
            for (j, row) in band.chunks_exact_mut(pitch).enumerate() {
                let i = ((y0 + j) * width + x0) * 4;
                for (v, p) in row.iter_mut().zip(pixels[i..i + 4 * pitch].chunks_exact(4)) {
                    *v = ((77 * p[2] as u16 + 150 * p[1] as u16 + 29 * p[0] as u16 + 128) >> 8)
                        as u8;
                }
            }
            let dividers: [_; 5] = std::array::from_fn(|i| {
                let offset = (((i as f32 - 2.) * 70. + 1.5) * height as f32 / 1200.).round() as i32;
                let mut best = None;
                for dy in -3i32..=3 {
                    let mut row = [(0., 0); 9];
                    for m in &cache.parts[1] {
                        m.row(
                            band,
                            pitch,
                            depth,
                            radius as i32 + offset - 4,
                            top as i32 + dy,
                            &mut row,
                        );
                    }
                    for (dx, (s, _)) in (-4i32..=4).zip(row) {
                        if s >= 0.72 {
                            let key = (
                                (s * 65535.).round() as u32,
                                -dx.abs().max(dy.abs()),
                                -dy,
                                -dx,
                            );
                            best = best.max(Some(key));
                        }
                    }
                }
                best.map(|(_, _, ny, nx)| (-nx, -ny))
            });
            let mut origin = (0, 0, 0, 0, 0);
            for &(dx, dy) in dividers.iter().flatten() {
                let mut support = 0;
                let mut exact = 0;
                for &(u, v) in dividers.iter().flatten() {
                    let d = (dx - u).abs().max((dy - v).abs());
                    support += u8::from(d <= 1);
                    exact += u8::from(d == 0);
                }
                if support >= 3 {
                    origin = origin.max((support, exact, -dx.abs().max(dy.abs()), -dy, -dx));
                }
            }
            if left && origin.0 < 3 {
                return None;
            }
            let mut pose = super::BarPose {
                x: x - origin.4,
                y: y - origin.3,
                dividers: origin.0,
                rails: [0; 6],
                slot_bounds: [None; 6],
                client: [width, height],
            };
            for slot in 0..6 {
                let cx = pose.slot(slot).0.round() as i32;
                let mut peak = None;
                for dy in -2..=2 {
                    let mut row = [(0., 0); 5];
                    for m in &cache.parts[0] {
                        m.row(
                            band,
                            pitch,
                            depth,
                            cx - x0 as i32 - 2,
                            pose.y - y0 as i32 + dy,
                            &mut row,
                        );
                    }
                    for (dx, (s, variant)) in (-2..=2).zip(row) {
                        if s >= 0.72 || (pose.dividers >= 3 && s >= 0.70) {
                            // Match the GPU tie order after quantisation.
                            let tier = if s >= 0.88 { 2 } else { 1 };
                            peak = peak.max(Some((
                                tier,
                                (s * 65535.).round() as u32,
                                variant,
                                -dy,
                                -dx,
                            )));
                        }
                    }
                }
                if let Some((tier, _, variant, ny, nx)) = peak {
                    pose.rails[slot] = tier;
                    pose.slot_bounds[slot] = Some(pose.frame_rect(slot, variant, -nx, -ny));
                }
            }
            pose.rails.iter().any(|&r| r != 0).then_some(pose)
        };
        search((width / 2) as i32, height as i32, false).or_else(|| {
            let unit = height as f32 / 1200.;
            search(
                (598. * unit).round() as i32,
                height as i32 + (2. * unit).round() as i32,
                true,
            )
        })
    })
}

#[test]
fn original_cards_preserve_visible_slot_geometry_and_reject_covered_slots() {
    for (file, rails) in [
        ("25cq-helm.png", [2, 2, 2, 2, 2, 1]),
        ("25cq-pants.png", [2, 2, 2, 0, 0, 0]),
    ] {
        let mut image = image::open(std::path::Path::new("../../test/fixtures").join(file))
            .unwrap()
            .into_rgba8();
        assert_eq!(image.dimensions(), (2560, 1600));
        for pixel in image.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let bar = locate_bar(image.as_raw(), 2560, 1600).unwrap();
        assert_eq!(bar.rails, rails, "{file}");
        assert_eq!(bar.slot_bounds.map(|r| r.is_some()), rails.map(|r| r != 0), "{file}");
    }
}

#[test]
fn native_mask_luma_matches_the_reference_sampler() {
    // Only client artwork is resized. No game frame is generated.
    for (part, [_, _, w, h]) in PARTS.into_iter().enumerate() {
        let src = &ART[[0, 1, 2, 3, 5, 6, 7, 0, 8, 2, 5][part]];
        for height in [576, 1080, 1152, 1351, 1440, 1600] {
            let w = extents(w, height)[0];
            let h = extents(h, height)[0];
            let axis = |i: i32, len: i32, n: u32| {
                ((i as f32 + 0.5) * n as f32 / len as f32 - 0.5).clamp(0., (n - 1) as f32)
            };
            for y in (0..h).step_by(7) {
                for x in (0..w).step_by(3) {
                    let LumaA([v, a]) = image::imageops::interpolate_bilinear(
                        src,
                        axis(x, w, src.width()),
                        axis(y, h, src.height()),
                    )
                    .unwrap();
                    assert_eq!(
                        opaque_luma(
                            src,
                            Axis::new(x, w, src.width()),
                            Axis::new(y, h, src.height())
                        ),
                        (a > 246).then_some(v.into())
                    );
                }
            }
        }
    }
}

#[test]
fn rounding_candidates_cover_both_endpoints() {
    for height in 360..=4320 {
        for [x, y, w, h] in PARTS {
            for (origin, size) in [(x, w), (y, h)] {
                let round = |units: i32| (units * height + 600).div_euclid(1200);
                let choices = extents(size, height);
                assert_eq!(choices[0], round(size));
                assert!(choices.contains(&(round(origin + size) - round(origin))));
            }
        }
    }
}
