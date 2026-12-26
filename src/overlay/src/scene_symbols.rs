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
    emblem_at(f, 2293. - ui_layout::tab_shift(f) as f32)
}

pub(crate) fn emblem_at(f: &Frame<'_>, center: f32) -> Option<(CharacterClass, f32)> {
    use CharacterClass::*;
    type Entries = Vec<(CharacterClass, [Symbol; 2])>;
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
            Some((
                owner,
                [
                    Symbol::filtered(&key, 0.91, 47, 32)?,
                    Symbol::filtered(&key, 0.91, 47, 44)?,
                ],
            ))
        })
        .collect()
    });
    if CLASSES.len() != 8 {
        return None;
    }
    let mut best = 0f32;
    let mut second = 0f32;
    let mut owner = None;
    for (class, symbols) in CLASSES.iter() {
        let score = symbols
            .iter()
            .flat_map(|t| [44., 48.].map(|size| t.score(f, Anchor::Right, center, 40., size)))
            .fold(0f32, f32::max);
        if score > best {
            second = best;
            best = score;
            owner = Some(*class);
        } else {
            second = second.max(score);
        }
    }
    (best >= 0.71 && best - second >= 0.13).then_some((owner?, best))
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
