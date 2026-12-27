//! Versioned, read-only client art. No player captures are embedded here.
use crate::{
    character_class::CharacterClass,
    paragon::Frame,
    ui_layout::{self, Anchor},
};
use std::{collections::HashMap, sync::LazyLock};

static ICONS: LazyLock<HashMap<u32, &'static [u8]>> = LazyLock::new(|| {
    let mut bytes: &'static [u8] = include_bytes!("../../../data/scene-art.pack");
    let mut result = HashMap::new();
    while !bytes.is_empty() {
        let id = u32::from_le_bytes(bytes[..4].try_into().unwrap());
        let len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        bytes = &bytes[8..];
        let (image, rest) = bytes.split_at(len);
        result.insert(id, image);
        bytes = rest;
    }
    result
});

pub(crate) fn bytes(key: &str) -> Option<&'static [u8]> {
    if let Some(id) = key.strip_prefix("scene-") {
        return ICONS.get(&id.parse().ok()?).copied();
    }
    crate::panel_assets::get(key)
}

pub(crate) fn power(key: &str) -> Option<u32> {
    static POWERS: LazyLock<HashMap<String, u32>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../data/scene-powers.json"))
            .expect("scene power references")
    });
    POWERS.get(key).copied()
}

const SIDE: usize = 17;
const N: usize = SIDE * SIDE;
fn at(i: usize, portion: f32) -> f32 {
    (i as f32 - 8.) * portion / SIDE as f32
}
pub(crate) struct Symbol {
    samples: [u8; N],
    portion: f32,
}
impl Symbol {
    pub fn new(key: &str, portion: f32, background: u8) -> Option<Self> {
        Self::filtered(key, portion, background, 0)
    }
    pub(crate) fn filtered(key: &str, portion: f32, background: u8, edge: u32) -> Option<Self> {
        let mut img = image::load_from_memory(bytes(key)?).ok()?.into_rgba8();
        // Match the game's filtered edges before measuring the thin strokes
        // of a class emblem. Resizing straight-alpha art produces black seams.
        if edge != 0 {
            for p in img.pixels_mut() {
                let a = p[3] as u32;
                p[1] = ((p[1] as u32 * a + (255 - a) * background as u32) / 255) as u8;
                p[3] = 255;
            }
            img = image::imageops::resize(&img, edge, edge, image::imageops::FilterType::Triangle);
        }
        let (w, h) = (img.width(), img.height());
        if w == 0 || h == 0 || !(0.2..=1.).contains(&portion) {
            return None;
        }
        let samples = std::array::from_fn(|i| {
            let x = (0.5 + at(i % SIDE, portion)) * w as f32;
            let y = (0.5 + at(i / SIDE, portion)) * h as f32;
            let [_, g, _, a] = img.get_pixel(x as u32, y as u32).0;
            ((g as u32 * a as u32 + background as u32 * (255 - a as u32)) / 255) as u8
        });
        Some(Self { samples, portion })
    }
    // Center and displayed width in the panel coordinate system. Never
    // sample a pixel in the neighbouring window or clamp a clipped badge.
    pub fn score(&self, f: &Frame<'_>, anchor: Anchor, x: f32, y: f32, size: f32) -> f32 {
        let (s, left) = anchor.mapping(f.width as i32, f.height as i32);
        let (x, y, size) = (x * s + left, y * s, size * s);
        if !ui_layout::valid(f) || size < 16. {
            return 0.;
        }
        let pad = size * self.portion * 0.5 + 2.;
        if x < pad || y < pad || x + pad >= f.width as f32 || y + pad >= f.height as f32 {
            return 0.;
        }
        let mut patches = [[0; N]; 9];
        for i in 0..N {
            let u = (x + at(i % SIDE, self.portion) * size) as usize;
            let v = (y + at(i / SIDE, self.portion) * size) as usize;
            for (shift, p) in patches.iter_mut().enumerate() {
                p[i] = f.pixels[4 * ((v + shift / 3 - 1) * f.width + u + shift % 3 - 1) + 1];
            }
        }
        patches
            .iter()
            .filter_map(|p| ui_layout::correlation(&self.samples, p))
            .fold(0., f32::max)
    }
}

#[cfg(test)]
pub(crate) fn emblem(f: &Frame<'_>) -> Option<(CharacterClass, f32)> {
    let reading = emblem_at(f, &[2293. - ui_layout::tab_shift(f) as f32])?;
    Some((reading.accepted()?, reading.correlation))
}

#[derive(serde::Serialize)]
pub(crate) struct Emblem {
    candidate: CharacterClass,
    pub(crate) correlation: f32,
    runner_up: f32,
    pub(crate) center: [f32; 2],
    side: f32,
}

impl Emblem {
    pub(crate) fn accepted(&self) -> Option<CharacterClass> {
        (self.correlation >= 0.71 && self.correlation - self.runner_up >= 0.13)
            .then_some(self.candidate)
    }
}

// Many thin strokes lie between samples. Read each patch once for all eight
// owners, with the same variance guard and NCC as ui_layout::correlation.
// The largest sum of squares is 289 * 255^2, well within a signed i32.
struct BadgeSamples {
    pixels: [i32; N],
    sum: i64,
    variance: i64,
}

impl BadgeSamples {
    fn new(pixels: [i32; N]) -> Self {
        let sum = pixels.iter().sum::<i32>() as i64;
        let squares = pixels.iter().map(|x| x * x).sum::<i32>() as i64;
        Self { pixels, sum, variance: N as i64 * squares - sum * sum }
    }

    fn similarity(&self, other: &Self) -> f32 {
        if self.variance.min(other.variance) < (64 * N * N) as i64 {
            return 0.;
        }
        let dot: i32 = self.pixels.iter().zip(&other.pixels).map(|(a, b)| a * b).sum();
        (N as i64 * dot as i64 - self.sum * other.sum) as f32
            / ((self.variance as f32) * (other.variance as f32)).sqrt()
    }
}

pub(crate) fn emblem_at(f: &Frame<'_>, centers: &[f32]) -> Option<Emblem> {
    use CharacterClass::*;
    type Entries = Vec<(CharacterClass, [BadgeSamples; 2])>;
    const PORTION: f32 = 0.91;
    static CLASSES: LazyLock<Entries> = LazyLock::new(|| {
        [
            (Barbarian, 3701249709u32),
            (Druid, 770678670),
            (Necromancer, 2606136205),
            (Rogue, 1847844600),
            (Sorcerer, 3440944301),
            (Spiritborn, 465144194),
            (Paladin, 1197188751),
            (Warlock, 1349815433),
        ]
        .into_iter()
        .filter_map(|(owner, id)| {
            let key = format!("scene-{id}");
            let art = [
                Symbol::filtered(&key, PORTION, 47, 32)?,
                Symbol::filtered(&key, PORTION, 47, 44)?,
            ];
            Some((owner, art.map(|s| BadgeSamples::new(s.samples.map(i32::from)))))
        })
        .collect()
    });
    if CLASSES.len() != CharacterClass::ALL.len() || !ui_layout::valid(f) {
        return None;
    }
    let (factor, left) = Anchor::Right.mapping(f.width as i32, f.height as i32);
    let mut peaks = [(0f32, [0.; 2], 0.); 8];
    // Include the native menu item's horizontal margins and pixel rounding.
    let radius = (3. * f.height as f32 / 1200.).ceil() as i32;
    for &anchor in centers {
        let (x, y) = (anchor * factor + left, 40. * factor);
        for side in [44. * factor, 48. * factor] {
            let pad = side * PORTION / 2. + radius as f32 + 1.;
            if side < 16. || x < pad || y < pad || x + pad >= f.width as f32 || y + pad >= f.height as f32 {
                continue;
            }
            let offsets: [usize; N] = std::array::from_fn(|i| {
                let u = (x + at(i % SIDE, PORTION) * side) as usize;
                let v = (y + at(i / SIDE, PORTION) * side) as usize;
                v * f.width + u
            });
            for dy in -1..=1 {
                for dx in -radius..=radius {
                    let delta = dy as isize * f.width as isize + dx as isize;
                    let sample = BadgeSamples::new(std::array::from_fn(|i| {
                        let pixel = offsets[i].wrapping_add_signed(delta);
                        i32::from(f.pixels[pixel * 4 + 1])
                    }));
                    for ((_, art), peak) in CLASSES.iter().zip(&mut peaks) {
                        let score = sample.similarity(&art[0]).max(sample.similarity(&art[1]));
                        if score > peak.0 {
                            *peak = (score, [x + dx as f32, y + dy as f32], side);
                        }
                    }
                }
            }
        }
    }
    let (index, &(best, center, side)) = peaks.iter().enumerate()
        .max_by(|a, b| a.1.0.total_cmp(&b.1.0))?;
    if best == 0. { return None; }
    peaks[index].0 = 0.;
    Some(Emblem {
        candidate: CLASSES[index].0,
        correlation: best,
        runner_up: peaks.iter().map(|p| p.0).fold(0., f32::max),
        center,
        side,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_client_frames_decode_and_have_unique_class_evidence() {
        let mut im = image::RgbaImage::from_pixel(2560, 1440, image::Rgba([45, 45, 45, 255]));
        let mut owners = std::collections::BTreeSet::new();
        for (id, data) in ICONS.iter() {
            let p = image::load_from_memory(data).unwrap().into_rgba8();
            if ![
                3701249709, 770678670, 2606136205, 1847844600, 3440944301, 465144194, 1197188751,
                1349815433,
            ]
            .contains(id)
            {
                continue;
            }
            let bg = image::RgbaImage::from_pixel(60, 60, image::Rgba([45, 45, 45, 255]));
            image::imageops::overlay(&mut im, &bg, 2263, 10);
            image::imageops::overlay(
                &mut im,
                &image::imageops::resize(&p, 48, 48, image::imageops::FilterType::Triangle),
                2269,
                16,
            );
            let (class, score) = emblem(&Frame {
                pixels: &im,
                width: 2560,
                height: 1440,
            })
            .unwrap_or_else(|| panic!("{id}"));
            assert!(owners.insert(class.id()), "{id} {class:?} {score}");
        }
        assert_eq!(owners.len(), 8);
    }
}
