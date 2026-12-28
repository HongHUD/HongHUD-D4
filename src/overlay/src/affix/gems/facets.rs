//! Match only the opaque inner facets. Socket tips are checked separately.
use super::{Grid, Icon};

struct Facets {
    points: Vec<(i32, i32, f32)>,
    norm: f32,
}

fn templates(size: i32, icon: Icon) -> Vec<Facets> {
    let mut result = Vec::new();
    let assets: &[&[u8]] = match icon {
        Icon::Ruby => &[
            include_bytes!(concat!(env!("OUT_DIR"), "/gem-2593128733")),
            include_bytes!(concat!(env!("OUT_DIR"), "/gem-2593128735")),
            include_bytes!(concat!(env!("OUT_DIR"), "/gem-2593128736")),
        ],
        Icon::Emerald => &[include_bytes!(concat!(env!("OUT_DIR"), "/gem-733033174"))],
        Icon::Skull => &[
            include_bytes!(concat!(env!("OUT_DIR"), "/gem-41568261")),
            include_bytes!(concat!(env!("OUT_DIR"), "/gem-41568262")),
            include_bytes!(concat!(env!("OUT_DIR"), "/gem-41568264")),
        ],
    };
    for data in assets {
        let image = image::load_from_memory(data).unwrap().into_rgba8();
        // The artwork extends beyond the opening. Odd sides also cover
        // centres on a single pixel instead of between adjacent pixels.
        for side in size - 4..=size + 5 {
            let art = image::imageops::resize(
                &image,
                side as u32,
                side as u32,
                image::imageops::FilterType::Triangle,
            );
            for dy in 0..=side % 2 {
                for dx in 0..=side % 2 {
                    let mut points = Vec::new();
                    for (x, y, p) in art.enumerate_pixels() {
                        let (u, v) = (x as i32 - side / 2 - dx, y as i32 - side / 2 - dy);
                        if p[3] >= 230
                            && (2 * u + 1).pow(2) + (2 * v + 1).pow(2) <= (size * 3 / 4).pow(2)
                        {
                            points.push((u, v, brightness(p[0], p[1], p[2])));
                        }
                    }
                    let mean = points.iter().map(|p| p.2).sum::<f32>() / points.len() as f32;
                    for p in &mut points {
                        p.2 -= mean;
                    }
                    let norm = points.iter().map(|p| p.2 * p.2).sum::<f32>().sqrt();
                    result.push(Facets { points, norm });
                }
            }
        }
    }
    result
}

fn brightness(r: u8, g: u8, b: u8) -> f32 {
    0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32
}

thread_local! {
    static BANK: std::cell::RefCell<[(i32, Vec<Facets>); 3]> =
        const { std::cell::RefCell::new([const { (0, Vec::new()) }; 3]) };
}

pub(super) fn similarity(grid: Grid, icon: Icon, pixel: impl Fn(i32, i32) -> (u8, u8, u8)) -> f32 {
    let size = grid.px(16) * 2;
    BANK.with_borrow_mut(|bank| {
        let slot = &mut bank[icon as usize];
        if slot.0 != size {
            *slot = (size, templates(size, icon));
        }
        let mut best = 0f32;
        for t in &slot.1 {
            let (mut sum, mut sq, mut dot) = (0., 0., 0.);
            for &(u, v, w) in &t.points {
                let (r, g, b) = pixel(u, v);
                let a = brightness(r, g, b);
                sum += a;
                sq += a * a;
                dot += w * a;
            }
            let var = sq - sum * sum / t.points.len() as f32;
            if var > 0. && t.norm > 0. {
                best = best.max(dot / (t.norm * var.sqrt()));
            }
        }
        best
    })
}

pub(super) fn classify(grid: Grid, pixel: impl Fn(i32, i32) -> (u8, u8, u8)) -> Option<Icon> {
    let mut hits = [Icon::Ruby, Icon::Skull, Icon::Emerald].into_iter()
        .filter(|&icon| similarity(grid, icon, &pixel) >= 0.80);
    let best = hits.next()?;
    hits.next().is_none().then_some(best)
}
