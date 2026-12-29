//! Mercenary (UI 1619675) MercStatus and MercTypeName share the localized
//! font 1300. Resolve the individual glyphs against the original client,
//! including the last character and the separate "active" label.
use crate::{
    paragon::Frame,
    ui_layout::{correlation, Anchor},
};

const SIDE: usize = 12;
const CELL: usize = SIDE * SIDE;
const GLYPHS: &[u8; 14 * CELL] = include_bytes!("../../../../data/scene-mercenary-names.bin");

fn word(f: &Frame<'_>, x: i32, y: i32, characters: std::ops::Range<usize>) -> Option<[i32; 4]> {
    let (s, left) = Anchor::Right.mapping(f.width as i32, f.height as i32);
    let (x, y) = (
        (x as f32 * s + left).round() as i32,
        (y as f32 * s).round() as i32,
    );
    let pitch = (23. * s).round() as i32;
    let mut best = 0.;
    let mut result = None;
    // The printed advance is rounded independently of the panel anchor.
    for d in [pitch, pitch - 1, pitch + 1] {
        let width = d * characters.len() as i32;
        if d < 8
            || x < 4
            || y < 4
            || x + width + 4 >= f.width as i32
            || y + d + 4 >= f.height as i32
        {
            continue;
        }
        let offsets: [usize; SIDE] = std::array::from_fn(|i| (2 * i + 1) * d as usize / (2 * SIDE));
        for v in y - 3..=y + 3 {
            for u in x - 3..=x + 3 {
                let mut score = 0.;
                for (i, glyph) in characters.clone().enumerate() {
                    let mut samples = [0; CELL];
                    let start = (v as usize * f.width + u as usize + i * d as usize) * 4 + 1;
                    for (line, &dy) in samples.chunks_exact_mut(SIDE).zip(&offsets) {
                        let row = &f.pixels[start + dy * f.width * 4..];
                        for (value, &dx) in line.iter_mut().zip(&offsets) {
                            *value = row[4 * dx];
                        }
                    }
                    let r = correlation(&GLYPHS[glyph * CELL..][..CELL], &samples).unwrap_or(0.);
                    if r < 0.36 {
                        score = 0.;
                        break;
                    }
                    score += r;
                }
                score /= characters.len() as f32;
                if score > best && score >= 0.48 {
                    best = score;
                    result = Some([u, v, width, d]);
                }
            }
        }
    }
    result
}

pub(super) fn line(
    f: &Frame<'_>,
    row: usize,
    owner: usize,
    matched: bool,
) -> Option<(i32, i32, i32)> {
    let (scale, offset) = Anchor::Right.mapping(f.width as i32, f.height as i32);
    let x = 1922 - 5 * row as i32;
    let y = 387 + 492 * row as i32;
    let [_, active_y, _, _] = word(f, x, y, 12..14)?;
    let name = word(f, x + 84, y, [0..3, 3..7, 7..10, 10..12][owner].clone())?;
    if active_y.abs_diff(name[1]) > 2 {
        return None;
    }
    // A mismatch underlines the role; a match underlines the name. Find
    // its actual ink extent rather than assuming a three-character name.
    let [u, v, w, h] = if matched {
        name
    } else {
        let (u, v) = Anchor::Right.xy(f.width as i32, f.height as i32, x, y - 37);
        [
            u,
            v,
            ((if row == 0 { 166. } else { 50. }) * scale).round() as i32,
            (24. * scale).round() as i32,
        ]
    };
    if u < 0 || v < 0 || u + w > f.width as i32 || v + h > f.height as i32 {
        return None;
    }
    let (mut first, mut last, mut bottom) = (u + w, u, v);
    for py in v..v + h {
        for px in u..u + w {
            let i = ((py as usize * f.width) + px as usize) * 4;
            let [b, g, r] = f.pixels[i..i + 3] else {
                unreachable!()
            };
            if r >= 116 && g >= 108 && b >= 90 {
                first = first.min(px);
                last = last.max(px);
                bottom = bottom.max(py);
            }
        }
    }
    if (last - first + 1) * 4 < w * 3 || (bottom - v) * 2 < h {
        return None;
    }
    Some((
        ((first as f32 - offset) / scale).round() as i32,
        ((bottom + 1) as f32 / scale).round() as i32 + 4,
        ((last - first + 1) as f32 / scale).round() as i32,
    ))
}
