//! Match only the opaque inner facets. Socket tips are checked separately.
use super::Grid;

struct Facets {
    points: Vec<(i32, i32, f32)>,
    norm: f32,
}

fn templates(size: i32) -> Vec<Facets> {
    let mut result = Vec::new();
    for data in [
        include_bytes!(concat!(env!("OUT_DIR"), "/gem-2593128735")).as_slice(),
        include_bytes!(concat!(env!("OUT_DIR"), "/gem-2593128736")).as_slice(),
    ] {
        let image = image::load_from_memory(data).unwrap().into_rgba8();
        for side in (size - 4..=size + 2).step_by(2) {
            let art = image::imageops::resize(
                &image,
                side as u32,
                side as u32,
                image::imageops::FilterType::Triangle,
            );
            let mut points = Vec::new();
            for (x, y, p) in art.enumerate_pixels() {
                let (u, v) = (x as i32 - side / 2, y as i32 - side / 2);
                if p[3] >= 230 && (2 * u + 1).pow(2) + (2 * v + 1).pow(2) <= (size * 3 / 4).pow(2) {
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
    result
}

fn brightness(r: u8, g: u8, b: u8) -> f32 {
    0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32
}

thread_local! {
    static BANK: std::cell::RefCell<(i32,Vec<Facets>)> = const { std::cell::RefCell::new((0,Vec::new())) };
}

pub(super) fn similarity(grid: Grid, pixel: impl Fn(i32, i32) -> (u8, u8, u8)) -> f32 {
    let size = grid.px(16) * 2;
    BANK.with_borrow_mut(|bank| {
        if bank.0 != size {
            *bank = (size, templates(size));
        }
        let mut best = 0f32;
        for t in &bank.1 {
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
