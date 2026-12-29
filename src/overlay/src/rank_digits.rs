//! Read current/max on a located node. Never infer missing strokes from the
//! target. Templates are small digit masks from the client's two SkillRank
//! controls. Every glyph must agree, including the denominator and slash.
use crate::paragon::Frame;
use std::sync::LazyLock;

const W: usize = 10;
const H: usize = 16;
const N: usize = W * H;
const MASKS: &[u8; 11 * N] = include_bytes!("../../../data/scene-digits.bin");

struct Alphabet([[f32; N]; 11]);
impl Alphabet {
    fn filtered(smooth: bool) -> Self {
        Self(std::array::from_fn(|d| {
            let raw = &MASKS[d * N..][..N];
            let mut a = std::array::from_fn(|i| {
                let mut sum = 0.;
                let weights = if smooth {
                    [1., 4., 6., 4., 1.]
                } else {
                    [0., 1., 4., 1., 0.]
                };
                for (v, &wv) in weights.iter().enumerate() {
                    for (u, &wu) in weights.iter().enumerate() {
                        let x = (i % W + u).saturating_sub(2).min(W - 1);
                        let y = (i / W + v).saturating_sub(2).min(H - 1);
                        sum += raw[x + y * W] as f32 * wu * wv;
                    }
                }
                sum
            });
            let mean = a.iter().sum::<f32>() / N as f32;
            let norm = a.iter().map(|&v| (v - mean).powi(2)).sum::<f32>().sqrt();
            for v in &mut a {
                *v = (*v - mean) / norm;
            }
            a
        }))
    }
}
static NORMAL: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::filtered(false));
static SMALL: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::filtered(true));

#[derive(Clone, Copy, Default, Debug)]
struct Reading {
    score: f32,
    x: f32,
    y: f32,
}
struct Search<'a> {
    f: &'a Frame<'a>,
    glyphs: &'static Alphabet,
    w: f32,
    h: f32,
}
impl Search<'_> {
    // Subpixel interpolation keeps a one-pixel-wide '1' visible at either
    // phase. All sample coordinates have been checked before entering here.
    fn patch(&self, x: f32, y: f32, width: f32) -> Option<([f32; N], f32)> {
        let (left, top) = (x - width / 2. - 0.5, y - self.h / 2. - 0.5);
        let mut patch = [0.; N];
        let mut sum = 0.;
        let mut sq = 0.;
        let cols: [(usize, f32); W] = std::array::from_fn(|k| {
            let u = left + (k as f32 + 0.5) * width / W as f32;
            (u as usize * 4, u.fract())
        });
        let light = |i| {
            let p: &[u8] = &self.f.pixels[i..];
            (p[0] as f32).min(p[1].min(p[2]) as f32 * 1.75)
        };
        let stride = self.f.width * 4;
        for j in 0..H {
            let v = top + (j as f32 + 0.5) * self.h / H as f32;
            let base = v as usize * stride;
            for (i, &(col, fx)) in cols.iter().enumerate() {
                let sample = |k| light(k) * (1. - fx) + light(k + 4) * fx;
                let g =
                    sample(base + col) * (1. - v.fract()) + sample(base + col + stride) * v.fract();
                sum += g;
                sq += g * g;
                patch[j * W + i] = g;
            }
        }
        let energy = sq - sum * sum / N as f32;
        (energy > N as f32 * 9. * 9.).then(|| (patch, energy.sqrt().recip()))
    }
    fn find<const SLASH: bool>(&self, x: f32, y: f32, dx: i32, dy: i32) -> [Reading; 11] {
        let mut best = [Reading::default(); 11];
        let width = if SLASH { self.w * 0.76 } else { self.w };
        // Integer reference offsets for coarse localization, then half a
        // reference pixel around the winning slash. Digits are constrained
        // by the baseline, pitch and full width of the fraction.
        let step = if SLASH && dx > 1 {
            self.h / 14.
        } else {
            self.h / 28.
        };
        for j in -dy..=dy {
            let v = y + j as f32 * step;
            for i in -dx..=dx {
                let u = x + i as f32 * step;
                let Some((pixels, norm)) = self.patch(u, v, width) else {
                    continue;
                };
                for digit in if SLASH { 10..11 } else { 0..10 } {
                    let score = self.glyphs.0[digit]
                        .iter()
                        .zip(&pixels)
                        .map(|(a, b)| a * b)
                        .sum::<f32>()
                        * norm;
                    if score > best[digit].score {
                        best[digit] = Reading { score, x: u, y: v };
                    }
                }
            }
        }
        best
    }
    fn digit(&self, slash: Reading, position: f32) -> Option<(u32, Reading)> {
        let scores = self.find::<false>(slash.x + position * self.w, slash.y, 3, 3);
        let (value, &best) = scores[..10]
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.score.total_cmp(&b.score))?;
        let next = scores[..10]
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != value)
            .map(|(_, v)| v.score)
            .fold(0., f32::max);
        (best.score >= 0.765 && best.score - next >= 0.103).then_some((value as u32, best))
    }
    fn ink(&self, x: f32, y: f32) -> (usize, usize, usize) {
        let (mut bright, mut blue, mut dim) = (0, 0, 0);
        for j in (y - 0.35 * self.h).round() as usize..(y + 0.35 * self.h).round() as usize {
            for i in (x - 0.41 * self.w).round() as usize..(x + 0.41 * self.w).round() as usize {
                let p = &self.f.pixels[(j * self.f.width + i) * 4..];
                if p[0] > 78 && p[1] > 55 && p[2] > 50 {
                    bright += 1;
                    if p[0].saturating_sub(p[2]) >= 37 && p[0].saturating_sub(p[1]) >= 28 {
                        blue += 1;
                    }
                }
                if p[0].max(p[1]).max(p[2]) < 3 {
                    dim += 1;
                }
            }
        }
        (bright, blue, dim)
    }

    // On a learned skill a blue single digit must also explain the space
    // reserved for a possible tens digit. A neutral link can shine through
    // there. Require the intact horizontal trim above it, no blue strokes
    // anywhere in the leading cell and no recognizable competing digit.
    fn clear_blue_prefix(&self, slash: Reading, units: Reading) -> bool {
        let x = slash.x - 1.9 * self.w;
        let left = (x - self.w * 0.45).round() as usize;
        let right = (x + self.w * 0.45).round() as usize;
        let top = (slash.y - self.h * 0.65).round() as usize;
        let bottom = (units.y + self.h * 0.5).round() as usize;
        let stride = self.f.width * 4;
        let mut trim = false;
        for y in top..bottom {
            let mut neutral = true;
            let (mut ridge, mut above, mut below) = (0u32, 0u32, 0u32);
            for u in left..right {
                let at = (y * self.f.width + u) * 4;
                let [b, g, r, _] = self.f.pixels[at..at + 4] else {
                    unreachable!()
                };
                if b > 78 && b.saturating_sub(r) >= 37 && b.saturating_sub(g) >= 28 {
                    return false;
                }
                neutral &= r.abs_diff(g) < 32 && b.abs_diff(g) < 40;
                ridge += u32::from(g);
                above += u32::from(self.f.pixels[at - stride + 1]);
                below += u32::from(self.f.pixels[at + stride + 1]);
            }
            // Contrast on both sides of the ridge survives the dark top
            // gradient of the tree. A flat occluder has no such edge.
            trim |= neutral
                && (y as f32) < slash.y - self.h * 0.35
                && ridge > above.max(below) + 2 * 9 * (right - left) as u32;
        }
        trim && self.digit(slash, -1.9).is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fraction {
    pub value: u32,
    pub blue: bool,
}

/// The slash is right-aligned to the rim even when the numerator changes
/// from one to two digits. A visible prefix cannot be dropped to salvage a
/// suffix. All dimensions are client pixels, independent of monitor DPI.
pub(crate) fn read(f: &Frame<'_>, x: f32, y: f32, limit: u32, height: f32) -> Option<Fraction> {
    read_fraction(f, x, y, limit, height, false)
}

pub(crate) fn read_skill(
    f: &Frame<'_>,
    x: f32,
    y: f32,
    height: f32,
    red_bezel: bool,
) -> Option<Fraction> {
    read_fraction(f, x, y, 15, height, red_bezel)
}

fn read_fraction(
    f: &Frame<'_>,
    x: f32,
    y: f32,
    limit: u32,
    height: f32,
    red_bezel: bool,
) -> Option<Fraction> {
    if !crate::ui_layout::valid(f)
        || !matches!(limit, 3 | 15 | 25)
        || height < 6.
        || !height.is_finite()
        || !x.is_finite()
        || !y.is_finite()
    {
        return None;
    }
    let width = height * 0.625;
    if x < width * 4.5 + 3.
        || x + width * 3.5 + 3. >= f.width as f32
        || y < height + 3.
        || y + height + 3. >= f.height as f32
    {
        return None;
    }
    let search = Search {
        f,
        glyphs: if height < 11.5 { &SMALL } else { &NORMAL },
        w: width,
        h: height,
    };
    let rough = search.find::<true>(x, y, 4, 3)[10];
    if rough.score < 0.64 {
        return None;
    }
    let slash = search.find::<true>(rough.x, rough.y, 1, 1)[10];
    if slash.score < 0.79 {
        return None;
    }
    let (first, d1) = search.digit(slash, 0.9)?;
    if limit < 10 {
        if first != limit {
            return None;
        }
    } else {
        let (last, d2) = search.digit(slash, 1.9)?;
        if first != limit / 10 || last != limit % 10 || (d2.y - d1.y).abs() > height * 0.12 {
            return None;
        }
    }
    let (mut value, units) = search.digit(slash, -0.9)?;
    let classify = |digit: Reading| {
        let (n, b, _) = search.ink(digit.x, digit.y);
        if n < 3 || (b > 1 && b * 3 < n * 2) {
            return None;
        }
        Some(b * 3 >= n * 2)
    };
    let blue = classify(units)?;
    let (prefix, leading_blue, blank) = search.ink(slash.x - 1.9 * width, units.y);
    if red_bezel && blue && leading_blue == 0 {
        // A narrow 1 on an active bezel is ambiguous with a clipped 41.
        if value == 1
            || blank as f32 > width * height * 0.42
            || !search.clear_blue_prefix(slash, units)
        {
            return None;
        }
    } else if prefix >= 3 {
        if limit < 10 {
            return None;
        }
        let (ten, tens) = search.digit(slash, -1.9)?;
        if ten == 0
            || classify(tens)? != blue
            || (tens.y - units.y).abs() > height * 0.1
            || search.ink(slash.x - 2.9 * width, units.y).0 >= 3
        {
            return None;
        }
        value += 10 * ten;
    } else if blank as f32 > width * height * 0.42 || prefix > 0 {
        return None;
    }
    if (blue && (limit != 15 || value == 0)) || (!blue && value > limit) {
        return None;
    }
    Some(Fraction { value, blue })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{imageops, Rgba, RgbaImage};
    fn frame(image: &RgbaImage) -> Frame<'_> {
        Frame {
            pixels: image.as_raw(),
            width: image.width() as usize,
            height: image.height() as usize,
        }
    }
    fn printed(value: u32, limit: u32, blue: bool) -> RgbaImage {
        let mut out = RgbaImage::from_pixel(400, 300, Rgba([12, 12, 12, 255]));
        let digits = value.to_string();
        for (i, ch) in format!("{value}/{limit}").bytes().enumerate() {
            let k = i as i32 - digits.len() as i32;
            let glyph = if ch == b'/' { 10 } else { (ch - b'0') as usize };
            let x = 200 + k * 10 - k.signum();
            let buf = image::GrayImage::from_raw(10, 16, MASKS[glyph * N..][..N].to_vec()).unwrap();
            let width = if k == 0 { 8 } else { 10 };
            let img = imageops::resize(&buf, width, 16, imageops::FilterType::Triangle);
            for (u, v, p) in img.enumerate_pixels() {
                let ink = 12 + (p[0] as u32 * 209 / 255) as u8;
                let gray = if k < 0 && blue { ink / 2 } else { ink };
                out.put_pixel(
                    (x - width as i32 / 2) as u32 + u,
                    142 + v,
                    Rgba([ink, gray, gray, 255]),
                );
            }
        }
        out
    }
    #[test]
    fn every_plain_rank_has_to_stand_on_its_own() {
        for limit in [3, 15, 25] {
            for value in 0..=limit {
                let image = printed(value, limit, false);
                assert_eq!(
                    read(&frame(&image), 200., 150., limit, 16.),
                    Some(Fraction { value, blue: false }),
                    "{value}/{limit}"
                );
            }
        }
        for (value, limit, blue, expected) in [
            (3, 15, true, 15),
            (19, 15, true, 15),
            (4, 3, false, 3),
            (5, 15, false, 25),
            (1, 25, false, 15),
            (1, 3, true, 3),
            (16, 15, false, 15),
            (2, 15, false, 3),
        ] {
            let image = printed(value, limit, blue);
            let seen = read(&frame(&image), 200., 150., expected, 16.);
            assert_eq!(
                seen,
                (blue && limit == 15).then_some(Fraction { value, blue }),
                "{value}/{limit}"
            );
        }
    }
    #[test]
    fn real_glyphs_keep_color_and_rank_on_resize() {
        let mut missed = Vec::new();
        for (file, positions) in [
            (
                "class/eternal-warlock-tree",
                &[
                    (1906, 625, 37),
                    (1906, 757, 23),
                    (2304, 757, 41),
                    (2304, 625, 6),
                ][..],
            ),
            ("class/eternal-tree-start", &[(2040, 1231, 19)][..]),
            ("warplan/tactics", &[(1494, 438, 1)][..]),
        ] {
            let mut original = image::open(format!("../../test/fixtures/{file}.png"))
                .unwrap()
                .into_rgba8();
            for p in original.pixels_mut() {
                p.0.swap(0, 2);
            }
            let war = file.starts_with("warplan");
            let (dx, dy, height, limit) = if war {
                (20., 38., 16.8, 3)
            } else {
                (10.5, 39.5, 13.7, 15)
            };
            for &(x, y, value) in positions {
                let piece = imageops::crop_imm(&original, x - 100, y - 80, 200, 200).to_image();
                for h in [720, 900, 1080, 1152, 1351, 1440, 1600, 2160] {
                    let size = (h * 200 + original.height() / 2) / original.height();
                    let mut image = RgbaImage::new(640, 540);
                    imageops::replace(
                        &mut image,
                        &imageops::resize(&piece, size, size, imageops::FilterType::Triangle),
                        72,
                        48,
                    );
                    let scale = size as f32 / 200.;
                    let seen = read(
                        &frame(&image),
                        72. + (100. + dx) * scale,
                        48. + (80. + dy) * scale,
                        limit,
                        height * scale,
                    );
                    if let Some(seen) = seen {
                        assert_eq!(seen, Fraction { value, blue: !war }, "{file} {value} {h}");
                    } else {
                        missed.push((value, h));
                    }
                }
            }
        }
        assert!(missed.is_empty(), "{missed:?}");
    }
    #[test]
    fn reject_partial_glyphs_and_unreadable_frames() {
        let image = printed(12, 15, false);
        for x in [176, 186, 196, 204, 214] {
            let mut masked = image.clone();
            imageops::replace(
                &mut masked,
                &RgbaImage::new(if x == 196 { 8 } else { 10 }, 16),
                x,
                142,
            );
            assert_eq!(
                read(&frame(&masked), 200., 150., 15, 16.),
                None,
                "covered {x}"
            );
        }
        assert_eq!(read(&frame(&image), -1., 120., 15, 16.), None);
        assert_eq!(read(&frame(&image), 200., 150., 15, 2.), None);
        assert_eq!(read(&frame(&image), 200., 150., 15, f32::NAN), None);
        assert_eq!(
            read(
                &Frame {
                    pixels: &[],
                    width: 1440,
                    height: 900
                },
                200.,
                150.,
                15,
                16.
            ),
            None
        );
    }
}
