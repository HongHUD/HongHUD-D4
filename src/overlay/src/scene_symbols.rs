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

// Compare only the tab icon named by the selected guide, never rank other classes.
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

pub(crate) fn mechanic_tab(f: &Frame<'_>, centers: &[f32], guide: CharacterClass) -> bool {
    use CharacterClass::*;
    const PORTION: f32 = 0.91;
    // The arsenal and soul shard pages have dedicated title readers. Enchantments
    // are on the skill and assignment pages and do not use a mechanic tab.
    let (id, cache): (u32, &Art) = match guide {
        Druid => (770678670, &DRUID),
        Necromancer => (2606136205, &NECROMANCER),
        Rogue => (1847844600, &ROGUE),
        Spiritborn => (465144194, &SPIRITBORN),
        Paladin => (1197188751, &PALADIN),
        Barbarian | Sorcerer | Warlock => return false,
    };
    type Art = std::sync::OnceLock<Option<[BadgeSamples; 2]>>;
    static DRUID: Art = Art::new();
    static NECROMANCER: Art = Art::new();
    static ROGUE: Art = Art::new();
    static SPIRITBORN: Art = Art::new();
    static PALADIN: Art = Art::new();
    let Some(art) = cache.get_or_init(|| {
        let key = format!("scene-{id}");
        let icons = [Symbol::filtered(&key, PORTION, 47, 32)?, Symbol::filtered(&key, PORTION, 47, 44)?];
        Some(icons.map(|s| BadgeSamples::new(s.samples.map(i32::from))))
    }) else { return false };
    if !ui_layout::valid(f) { return false; }
    let (factor, left) = Anchor::Right.mapping(f.width as i32, f.height as i32);
    // Include the native menu item's horizontal margins and pixel rounding.
    let radius = (3. * f.height as f32 / 1200.).ceil() as i32;
    for &anchor in centers {
        let (x, y) = (anchor * factor + left, 40. * factor);
        let pitch = 63. * f.height as f32 / 1200.;
        let active = f.tab_red(x, y);
        if active < 35. || active - f.tab_red(x - pitch, y).max(f.tab_red(x + pitch, y)) < 27. {
            continue;
        }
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
                    if sample.similarity(&art[0]).max(sample.similarity(&art[1])) >= 0.71 {
                        return true;
                    }
                }
            }
        }
    }
    false
}
