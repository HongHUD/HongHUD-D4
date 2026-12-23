//! Set member artwork is shared by some set names. Compare the central
//! inscription against *all* members, and reject an ambiguous runner-up.
//! Unique and mythic charms have shared art and always require the tooltip.
use super::{Frame, SLOTS};
use crate::{panel_assets, ui_layout::Anchor};
use std::{collections::BTreeMap, sync::LazyLock};
const SIDE: usize = 17;
const N: usize = SIDE * SIDE;
fn offset(n: usize) -> f32 {
    (n as f32 - 8.) * 2.6
}
struct Template {
    member: String,
    samples: [f32; N],
}
fn normalize(mut samples: [f32; N]) -> Option<[f32; N]> {
    let mean = samples.iter().sum::<f32>() / N as f32;
    let mut total = 0.;
    for s in &mut samples {
        *s -= mean;
        total += *s * *s;
    }
    if total < N as f32 * 100. {
        return None;
    }
    let factor = total.sqrt().recip();
    for s in &mut samples {
        *s *= factor;
    }
    Some(samples)
}
static SETS: LazyLock<Vec<Template>> = LazyLock::new(|| {
    let members: BTreeMap<u32, String> =
        serde_json::from_str(include_str!("../../../../data/scene-charms.json"))
            .expect("client set member table");
    members
        .into_iter()
        .filter_map(|(id, member)| {
            let art = image::load_from_memory(panel_assets::get(&format!("talisman-{id}"))?)
                .ok()?
                .into_rgba8();
            let (w, h) = (art.width() as f32, art.height() as f32);
            let samples = normalize(std::array::from_fn(|i| {
                let x = w * 0.5 + offset(i % SIDE) * w / 100.;
                let y = h * 0.5 + offset(i / SIDE) * w / 100.;
                let [_, g, _, a] = art.get_pixel(x as u32, y as u32).0;
                30. + (g as f32 - 30.) * a as f32 / 255.
            }))?;
            Some(Template { member, samples })
        })
        .collect()
});

pub(super) fn read(f: &Frame<'_>, index: usize, member: &str) -> bool {
    let (s, left) = Anchor::Right.mapping(f.width as i32, f.height as i32);
    let (x, y) = SLOTS[index];
    let (x, y) = (
        x as f32 * s + left,
        (y + if index == 1 || index >= 6 || index == 2 {
            4
        } else {
            3
        }) as f32
            * s,
    );
    let margin = offset(SIDE - 1) * s + 2.;
    if x < margin || y < margin || x + margin >= f.width as f32 || y + margin >= f.height as f32 {
        return false;
    }
    let mut best = 0f32;
    let mut rival = 0f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let Some(samples) = normalize(std::array::from_fn(|i| {
                let u = (x + offset(i % SIDE) * s + dx as f32).floor() as usize;
                let v = (y + offset(i / SIDE) * s + dy as f32).floor() as usize;
                f.pixels[(v * f.width + u) * 4 + 1] as f32
            })) else {
                continue;
            };
            for t in SETS.iter() {
                let mut dots = [0f32; 4];
                for i in 0..N {
                    dots[i % 4] += samples[i] * t.samples[i];
                }
                let value = dots.iter().sum::<f32>();
                if t.member == member {
                    best = best.max(value);
                } else {
                    rival = rival.max(value);
                }
            }
        }
    }
    best >= 0.75 && best - rival >= 0.14
}
