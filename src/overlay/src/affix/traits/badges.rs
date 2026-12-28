use super::{contains, roll_box, Grid, RectI, ScanJob};

// 74542 UIFontIcons. Only the reference artwork is resampled. All glyphs
// at a scale share the same source patch, ink test and normalization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Badge {
    Greater,
    TemperGreater,
    // Star shape confirmed, but the tint cannot identify the subtype.
    Star,
    Defense,
    Offensive,
    Weapon,
    Resource,
    Mobility,
    Utility,
}

impl Badge {
    pub(super) fn category(self) -> Option<&'static str> {
        match self {
            Self::Defense => Some("defensive"),
            Self::Offensive => Some("offensive"),
            Self::Weapon => Some("weapon"),
            Self::Resource => Some("resource"),
            Self::Mobility => Some("mobility"),
            Self::Utility => Some("utility"),
            Self::Greater | Self::TemperGreater | Self::Star => None,
        }
    }

    pub(super) fn is_category(self) -> bool {
        self.category().is_some()
    }
}

struct Glyph {
    kind: Badge,
    enhanced: bool,
    weights: Vec<f32>,
}

struct Bank {
    height: usize,
    sizes: Vec<(i32, Vec<Glyph>)>,
    sums: Vec<[i64; 4]>,
}

impl Bank {
    fn new(grid: Grid, height: usize) -> Self {
        macro_rules! art {
            ($key:literal) => {
                include_bytes!(concat!(env!("OUT_DIR"), "/card-", $key)).as_slice()
            };
        }
        let images = [
            (Badge::Greater, false, art!("greater")),
            (Badge::Greater, true, art!("enhanced")),
            (Badge::TemperGreater, false, art!("temper-greater")),
            (Badge::Defense, false, art!("temper-defensive")),
            (Badge::Offensive, false, art!("temper-offensive")),
            (Badge::Weapon, false, art!("temper-weapon")),
            (Badge::Resource, false, art!("temper-resource")),
            (Badge::Mobility, false, art!("temper-mobility")),
            (Badge::Utility, false, art!("temper-utility")),
        ]
        .map(|(kind, enhanced, bytes)| {
            let art = image::load_from_memory(bytes).unwrap().into_rgba8();
            let red = image::GrayImage::from_fn(art.width(), art.height(), |x, y| {
                let p = art.get_pixel(x, y);
                image::Luma([((p[0] as u16 * p[3] as u16) / 255) as u8])
            });
            (kind, enhanced, red)
        });
        let mut sizes = Vec::new();
        for side in grid.px(14)..=grid.px(18) {
            let mut glyphs = Vec::new();
            for (kind, enhanced, red) in &images {
                let size = side as u32;
                let ink =
                    image::imageops::resize(red, size, size, image::imageops::FilterType::Triangle);
                let mean = ink.iter().map(|&v| v as f32).sum::<f32>() / (side * side) as f32;
                let mut weights: Vec<_> = ink.iter().map(|&v| v as f32 - mean).collect();
                let norm = weights.iter().map(|v| v * v).sum::<f32>().sqrt();
                for w in &mut weights {
                    *w /= norm;
                }
                glyphs.push(Glyph {
                    kind: *kind,
                    enhanced: *enhanced,
                    weights,
                });
            }
            sizes.push((side, glyphs));
        }
        Self {
            height,
            sizes,
            sums: Vec::new(),
        }
    }
}

thread_local! {
    static GLYPHS: std::cell::RefCell<Option<Bank>> = const { std::cell::RefCell::new(None) };
}

// The stamp covers the same search region as the matcher, including
// negative observations. A new star may appear outside an unchanged OCR box.
fn search(job: &ScanJob, left: i32, row: RectI) -> Option<(std::ops::RangeInclusive<i32>, std::ops::RangeInclusive<i32>, RectI)> {
    let grid = Grid::new(job)?;
    let crop = job.crop;
    if !contains(crop, row) || !roll_box(grid, left, row) {
        return None;
    }
    // The OCR polygon may include the icon. Its left edge is never the
    // icon's origin. Use the power-line gutter and the row's vertical band.
    let mid = row.y + row.h / 2;
    let max = grid.px(18);
    let xs = left + grid.px(7)..=left + grid.px(14);
    let ys = mid - grid.px(2)..=mid + grid.px(5);
    let x0 = (*xs.start() - max / 2).max(crop.x);
    let x1 = (*xs.end() + (max + 1) / 2).min(crop.x + crop.w);
    let y0 = (*ys.start() - max / 2).max(crop.y);
    let y1 = (*ys.end() + (max + 1) / 2).min(crop.y + crop.h);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    Some((xs, ys, RectI { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }))
}

pub(super) fn bounds(job: &ScanJob, left: i32, row: RectI) -> Option<RectI> {
    Some(search(job, left, row)?.2)
}

pub(super) fn badge(job: &ScanJob, left: i32, row: RectI) -> Option<(Badge, i32, i32)> {
    let grid = Grid::new(job)?;
    let (xs, ys, region) = search(job, left, row)?;
    let crop = job.crop;
    let offset = |x: i32, y: i32| ((y - crop.y) * crop.w + x - crop.x) as usize * 4;
    let (x0, y0) = (region.x, region.y);
    let (x1, y1) = (x0 + region.w, y0 + region.h);
    GLYPHS.with_borrow_mut(|cache| {
        if cache.as_ref().is_none_or(|b| b.height != job.height) {
            *cache = Some(Bank::new(grid, job.height));
        }
        let Bank { sizes, sums, .. } = cache.as_mut()?;
        // A local summed-area table shares the ink and contrast tests across
        // all positions and sizes. Axes and wings need not have a bright center.
        let stride = (x1 - x0 + 1) as usize;
        sums.clear();
        sums.resize(stride, [0; 4]);
        for y in y0..y1 {
            let mut row = [0; 4];
            sums.push(row);
            for p in job.pixels[offset(x0, y)..offset(x1, y)].chunks_exact(4) {
                let (b, g, r) = (p[0], p[1], p[2]);
                row[0] += i64::from(r >= 110 && r.saturating_sub(g.max(b)) >= 38);
                row[1] +=
                    i64::from(r.min(g).min(b) >= 110 && r.max(g).max(b) - r.min(g).min(b) < 55);
                row[2] += r as i64;
                row[3] += i64::from(r) * i64::from(r);
                let above = sums[sums.len() - stride];
                sums.push(std::array::from_fn(|i| above[i] + row[i]));
            }
        }
        let mut best = 0.80;
        let mut hit = None;
        let mut silver_star = (0f32, 0, 0);
        let mut category_peak = 0f32;
        let mut star_peak = 0f32;
        // Compare all candidates in one pass. Under a tint the star loses its
        // red core. Both native star shapes must then agree at the same scale
        // and position, and outperform competing silver category glyphs.
        for (side, glyphs) in sizes.iter() {
            let n = *side;
            let area = i64::from(n) * i64::from(n);
            let w = n as usize;
            for y in ys.clone() {
                let v = y - n / 2;
                if v < y0 || v + n > y1 {
                    continue;
                }
                for x in xs.clone() {
                    let u = x - n / 2;
                    if u < x0 || u + n > x1 {
                        continue;
                    }
                    let a = (v - y0) as usize * stride + (u - x0) as usize;
                    let b = a + w * stride;
                    let total =
                        |i: usize| sums[b + w][i] - sums[b][i] - sums[a + w][i] + sums[a][i];
                    let (red, silver) = (total(0), total(1));
                    let star = red * 25 >= area && silver * 25 >= area;
                    let enhanced = red * 10 >= area && silver >= 1;
                    let pale = silver * 10 >= area;
                    if !star && !enhanced && !pale {
                        continue;
                    }
                    let variance = total(3) as f32 - (total(2) as f32).powi(2) / area as f32;
                    if variance < 625. * area as f32 {
                        continue;
                    }
                    let norm = variance.sqrt();
                    let mut other_star: Option<f32> = None;
                    for glyph in glyphs {
                        let valid = match glyph.kind {
                            Badge::Greater if glyph.enhanced => enhanced || pale,
                            Badge::Greater | Badge::TemperGreater => star || pale,
                            _ => pale,
                        };
                        if !valid {
                            continue;
                        }
                        let mut dot = 0.;
                        for (j, weights) in glyph.weights.chunks_exact(w).enumerate() {
                            let start = offset(u, v + j as i32);
                            let pixels = job.pixels[start..start + 4 * w].chunks_exact(4);
                            for (p, weight) in pixels.zip(weights) {
                                dot += p[2] as f32 * weight;
                            }
                        }
                        let score = dot / norm;
                        let colored = if glyph.enhanced { enhanced } else { star };
                        if glyph.kind.is_category() {
                            category_peak = category_peak.max(score);
                            if red != 0 || score < 0.90 { continue; }
                        } else {
                            star_peak = star_peak.max(score);
                            if pale && !colored && !glyph.enhanced {
                                if let Some(previous) = other_star {
                                    let both = previous.min(score);
                                    if both > silver_star.0 { silver_star = (both, x, y); }
                                }
                                other_star = Some(score);
                            }
                            if !colored { continue; }
                        }
                        if score > best {
                            best = score;
                            hit = Some((glyph.kind, x, y));
                        }
                    }
                }
            }
        }
        if silver_star.0 >= 0.85 && silver_star.0 > best && silver_star.0 >= category_peak + 0.10 {
            return Some((Badge::Star, silver_star.1, silver_star.2));
        }
        hit.filter(|(kind, _, _)| !kind.is_category() || best > star_peak)
    })
}
