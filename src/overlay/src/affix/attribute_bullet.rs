//! ItemTooltipAttributeBullet is an inline icon. The font, text scale and
//! atlas size describe different things. Only the alpha comes from the game.
//! Reconstruct the template at adjacent sizes and subpixel phases, and test
//! the observed interior separately. No match is never evidence of a temper.
use super::ScanJob;
use crate::matcher::RectI;
use std::cell::RefCell;

const ALPHA: &[u8; 196] = include_bytes!("../../../../data/scene-attribute-bullet.bin");
struct Kernel {
    weights: Vec<f32>,
    center: [f32; 2],
    side: f32,
}
struct Bank {
    height: usize,
    radius: i32,
    kernels: Vec<Kernel>,
}

fn alpha(x: f32, y: f32) -> f32 {
    let (u, v) = (x.floor() as i32, y.floor() as i32);
    let mut value = 0.;
    for b in v..=v + 1 {
        for a in u..=u + 1 {
            if (0..14).contains(&a) && (0..14).contains(&b) {
                value += ALPHA[(b * 14 + a) as usize] as f32
                    * (1. - (x - a as f32).abs())
                    * (1. - (y - b as f32).abs());
            }
        }
    }
    value
}

impl Bank {
    fn new(height: usize) -> Self {
        // 14x14 atlas glyph, 0.8 inline factor, style 15. The renderer's
        // em rounding is unknown. Search around half-atlas size in UI units.
        let unit = height as f32 / 1200.;
        let radius = (4.5 * unit).ceil() as i32;
        let mut kernels = Vec::new();
        for side in [7. * unit, 6.6 * unit, 7.8 * unit] {
            for py in -1..=1 {
                for px in -1..=1 {
                    let center = [px as f32 / 3., py as f32 / 3.];
                    let mut weights = Vec::new();
                    for j in -radius..=radius {
                        for i in -radius..=radius {
                            let mut sum = 0.;
                            for dy in [-0.25, 0.25] {
                                for dx in [-0.25, 0.25] {
                                    sum += alpha(
                                        (i as f32 + dx - center[0]) * 14. / side + 6.5,
                                        (j as f32 + dy - center[1]) * 14. / side + 6.5,
                                    );
                                }
                            }
                            weights.push(sum * 0.25);
                        }
                    }
                    let mean = weights.iter().sum::<f32>() / weights.len() as f32;
                    let norm = weights
                        .iter()
                        .map(|v| (v - mean).powi(2))
                        .sum::<f32>()
                        .sqrt();
                    for v in &mut weights {
                        *v = (*v - mean) / norm;
                    }
                    kernels.push(Kernel {
                        weights,
                        center,
                        side,
                    });
                }
            }
        }
        Self {
            height,
            radius,
            kernels,
        }
    }
    fn locate(&self, job: &ScanJob, left: i32, row: RectI) -> Option<Hit> {
        let unit = job.height as f32 / 1200.;
        let p = |v: f32| (v * unit).round() as i32;
        // OCR's power-line left edge is only a seed. Search the adjacent text
        // baseline, requiring a neutral ring, darker center and clear corners.
        let (cx, cy) = (left + p(10.5) - job.crop.x, row.y + row.h / 2 - job.crop.y);
        let w = job.crop.w;
        let h = job.crop.h;
        let radius = self.radius;
        let (rx, ry) = (p(4.).max(3), p(5.).max(3));
        let offset = |x, y| ((y * w + x) * 4) as usize;
        let mut best = 0.90;
        let mut hit = None;
        let mut values = Vec::with_capacity(((radius * 2 + 1).pow(2)) as usize);
        for y in (cy - ry).max(radius)..=(cy + ry).min(h - 1 - radius) {
            for x in (cx - rx).max(radius)..=(cx + rx).min(w - 1 - radius) {
                let at = offset(x, y);
                let center = job.pixels[at + 1];
                let g = |dx, dy| job.pixels[offset(x + dx, y + dy) + 1];
                let d = p(2.).max(1);
                let arms = [g(0, d), g(d, 0), g(0, -d), g(-d, 0)];
                if arms
                    .iter()
                    .filter(|&&l| l > center.saturating_add(18))
                    .count()
                    < 3
                {
                    continue;
                }
                let mut sum = 0.;
                let mut squares = 0.;
                // A uniform tint behind the glyph can shift R-G and B-G
                // without changing their spatial variation. Compare variation
                // to the actual stroke contrast, not the absolute colour.
                let mut chroma = [(0f32, 0f32); 2];
                values.clear();
                for j in y - radius..=y + radius {
                    for c in
                        job.pixels[offset(x - radius, j)..offset(x + radius + 1, j)].chunks_exact(4)
                    {
                        let v = c[1] as f32;
                        for (moments, value) in chroma.iter_mut().zip([c[0], c[2]]) {
                            let d = value as f32 - v;
                            moments.0 += d;
                            moments.1 += d * d;
                        }
                        sum += v;
                        squares += v * v;
                        values.push(v);
                    }
                }
                let n = values.len() as f32;
                let energy = squares - sum * sum / n;
                // The native ink is nearly neutral. Reject coloured symbols
                // with chroma deviation over 40% of the luminance proxy.
                if energy < 8. * 8. * n
                    || chroma
                        .iter()
                        .any(|&(s, q)| q - s * s / n > 0.4 * 0.4 * energy)
                {
                    continue;
                }
                let norm = energy.sqrt();
                for k in &self.kernels {
                    let score = values
                        .iter()
                        .zip(&k.weights)
                        .map(|(a, b)| a * b)
                        .sum::<f32>()
                        / norm;
                    if score > best {
                        best = score;
                        hit = Some(Hit {
                            x: (x + job.crop.x) as f32 + k.center[0],
                            y: (y + job.crop.y) as f32 + k.center[1],
                            side: k.side,
                            score,
                        });
                    }
                }
            }
        }
        hit
    }
}

#[derive(serde::Serialize)]
pub(super) struct Hit {
    x: f32,
    y: f32,
    side: f32,
    score: f32,
}
pub(super) fn locate(job: &ScanJob, left: i32, row: RectI) -> Option<Hit> {
    // Below six pixels the central hole is not reliably resolved.
    if job.height as f32 * 7. / 1200. < 6.
        || job.height > 16384
        || job.crop.w <= 0
        || job.crop.h <= 0
        || job.crop.w > 16384
        || job.crop.h > 16384
        || job.pixels.len() != job.crop.w as usize * job.crop.h as usize * 4
    {
        return None;
    }
    thread_local! {static BANK:RefCell<Option<Bank>>=const{RefCell::new(None)};}
    BANK.with_borrow_mut(|b| {
        if b.as_ref().is_none_or(|t| t.height != job.height) {
            *b = Some(Bank::new(job.height));
        }
        b.as_ref()?.locate(job, left, row)
    })
}
