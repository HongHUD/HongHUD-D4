//! Bound all sample coordinates to the WGC client area. Coordinates in a
//! panel's reference art are independent of desktop DPI and aspect ratio.
use crate::paragon::Frame;

#[derive(Clone, Copy)]
pub(crate) enum Anchor {
    Left,
    Center,
    Right,
}
impl Anchor {
    pub fn mapping(self, width: i32, height: i32) -> (f32, f32) {
        let factor = height as f32 / 1440.;
        let side = match self {
            Self::Left => 0.,
            Self::Center => 0.5,
            Self::Right => 1.,
        };
        (factor, side * (width as f32 - 2560. * factor))
    }
    pub fn xy(self, width: i32, height: i32, x: i32, y: i32) -> (i32, i32) {
        let (factor, offset) = self.mapping(width, height);
        (
            (x as f32 * factor + offset).round() as i32,
            (y as f32 * factor).round() as i32,
        )
    }
    /// Convert the centre of a reference pixel into the active client image.
    /// At 2:1 reduction rounding the leading edge skips alternate strokes.
    pub fn sample(self, f: &Frame<'_>, x: usize, y: usize) -> [u8; 3] {
        let (s, left) = self.mapping(f.width as i32, f.height as i32);
        let u = ((x as f32 + 0.5) * s + left).floor() as i32;
        let v = ((y as f32 + 0.5) * s).floor() as i32;
        if !(0..f.width as i32).contains(&u) || !(0..f.height as i32).contains(&v) {
            return [0; 3];
        }
        let i = 4 * (v as usize * f.width + u as usize);
        f.pixels
            .get(i..i + 3)
            .map_or([0; 3], |p| [p[2], p[1], p[0]])
    }

    /// Match a text stroke mask against the filtered intensity, including
    /// subpixel shifts. Solid patches and text clipped by the window fail.
    pub fn lettering(
        self,
        f: &Frame<'_>,
        (x, y): (usize, usize),
        (dx, dy): (usize, usize),
        reference: &[u64; 4],
        dark: bool,
    ) -> f32 {
        let (s, left) = self.mapping(f.width as i32, f.height as i32);
        let mut target = [0u8; 256];
        let mut samples = [[0u8; 256]; 9];
        for (i, value) in target.iter_mut().enumerate() {
            *value = if (reference[i / 64] >> (i % 64)) & 1 != 0 {
                255
            } else {
                0
            };
            let u = left + (x as f32 + 0.5 + (8 * (i / 64) + i % 8) as f32 * dx as f32) * s;
            let v = (y as f32 + 0.5 + ((i % 64) / 8) as f32 * dy as f32) * s;
            if u < 1. || v < 1. || u >= f.width as f32 - 1. || v >= f.height as f32 - 1. {
                return 0.;
            }
            for (j, patch) in samples.iter_mut().enumerate() {
                let x = (u + 0.5 * (j % 3) as f32 - 0.5) as usize;
                let y = (v + 0.5 * (j / 3) as f32 - 0.5) as usize;
                let g = f.pixels[(y * f.width + x) * 4 + 1];
                patch[i] = if dark { 255 - g } else { g };
            }
        }
        samples
            .iter()
            .filter_map(|actual| correlation(&target, actual))
            .fold(0., f32::max)
    }
    pub fn rgb(self, f: &Frame<'_>, x: usize, y: usize) -> [u8; 3] {
        let (x, y) = self.xy(f.width as i32, f.height as i32, x as i32, y as i32);
        if x < 0 || y < 0 || x as usize >= f.width || y as usize >= f.height {
            return [0; 3];
        }
        let i = (y as usize * f.width + x as usize) * 4;
        let Some(p) = f.pixels.get(i..i + 3) else {
            return [0; 3];
        };
        [p[2], p[1], p[0]]
    }
}

pub(crate) fn valid(f: &Frame<'_>) -> bool {
    f.height >= 240
        && f.width >= 320
        && f.width.checked_mul(f.height).and_then(|n| n.checked_mul(4)) == Some(f.pixels.len())
}

/// Normalized correlation after removing the mean. A continuous score is
/// useful for inspection, but a flat patch cannot certify anything.
pub(crate) fn correlation(expected: &[u8], actual: &[u8]) -> Option<f32> {
    if expected.len() != actual.len() || expected.is_empty() {
        return None;
    }
    let (mut a, mut b, mut aa, mut ab, mut bb) = (0i64, 0i64, 0i64, 0i64, 0i64);
    for (&l, &r) in expected.iter().zip(actual) {
        let (l, r) = (i64::from(l), i64::from(r));
        a += l;
        b += r;
        aa += l * l;
        ab += l * r;
        bb += r * r;
    }
    let n = actual.len() as i64;
    let (l, r) = (n * aa - a * a, n * bb - b * b);
    if l < 64 * n * n || r < 64 * n * n {
        return None;
    }
    Some((n * ab - a * b) as f32 / ((l as f32) * (r as f32)).sqrt())
}

const TABS: &[u8; 5 * 17 * 17 + 6] = include_bytes!("../../../data/scene-anchors.bin");
/// Shoulder prompts move the two strips independently. Content, equipment
/// slots and the wheel below keep the same right-hand anchor.
pub(crate) fn shoulder_tabs(f: &Frame<'_>) -> bool {
    let button = |x: usize| {
        let mut paper = 0;
        let mut ink = 0;
        for dy in (28..=50).step_by(3) {
            for dx in (0..36).step_by(3) {
                let [r, g, b] = Anchor::Right.sample(f, x + dx, dy);
                if g >= 126 && r.abs_diff(g) < 32 && b.abs_diff(g) < 39 {
                    paper += 1;
                }
                if g < 92 {
                    ink += 1;
                }
            }
        }
        paper >= 44 && (7..=51).contains(&ink)
    };
    valid(f) && button(2497) && button(2084)
}
pub(crate) fn mechanic_selected(f: &Frame<'_>) -> bool {
    let shift = tab_shift(f);
    [2269, 2284, 2314].into_iter().all(|x| {
        let [r, g, b] = Anchor::Right.sample(f, x - shift, 16);
        r > 75 && r.saturating_sub(g) > 39 && r.saturating_sub(b) > 49
    })
}
pub(crate) fn tab_shift(f: &Frame<'_>) -> usize {
    if shoulder_tabs(f) {
        55
    } else {
        0
    }
}

/// Verify both small tabs together. A red patch alone also occurs on
/// combat frames, the blacksmith and several activity panels.
pub(crate) fn tree_tabs(frame: &Frame<'_>, full: bool, skills: bool) -> bool {
    let (w, h) = (frame.width as f32, frame.height as f32);
    let s = h / 1440.;
    let (cx, cy) = if full {
        (w * 0.5, h * 0.04)
    } else {
        (w - h * 0.32, h * 0.101)
    };
    let label = |x: f32, y: f32, half: f32, active: bool| {
        let start = 5 * 17 * 17 + if active { 0 } else { 3 };
        let material = &TABS[start..start + 3];
        let mut columns = 0;
        let (mut ink, mut plate) = (0, 0);
        for col in -14i32..=14 {
            let u = (x + col as f32 * half * s / 10.).floor() as i32;
            if !(0..frame.width as i32).contains(&u) {
                return false;
            }
            let before = ink;
            for row in -5..=5 {
                let v = (y + row as f32 * 2. * s).floor() as i32;
                if !(0..frame.height as i32).contains(&v) {
                    return false;
                }
                let i = (v as usize * frame.width + u as usize) * 4;
                let [b, g, r] = [frame.pixels[i], frame.pixels[i + 1], frame.pixels[i + 2]];
                if col.abs() <= 10 && r.min(g).min(b) > 124 {
                    ink += 1;
                }
                if r.abs_diff(material[0]) <= 51
                    && g.abs_diff(material[1]) <= 38
                    && b.abs_diff(material[2]) <= 36
                    && if active {
                        r.saturating_sub(g.max(b)) > 38
                    } else {
                        r.abs_diff(g) <= 19 && g.abs_diff(b) <= 18
                    }
                {
                    plate += 1;
                }
            }
            if ink - before >= 2 {
                columns += 1;
            }
        }
        columns >= 11 && (60..=185).contains(&ink) && plate >= 62
    };
    // Some layouts widen the right panel and move both labels together.
    [(0., 0.), (-33., 11.)].into_iter().any(|(dx, dy)| {
        let (x, y) = (cx + dx * s, cy + dy * s);
        label(x - 55. * s, y, 34., skills) && label(x + 62. * s, y, 22., !skills)
    }) || (skills && locked_paragon_tab(frame, full))
}

const TREE_LABELS: &[u8; 6 * 12 * 12] = include_bytes!("../../../data/scene-tree-labels.bin");

/// Before the character unlocks the board, the game moves the active
/// Skills tab to the left and dims the longer Paragon level requirement.
/// Check the strokes of both titles and the level suffix, never the level.
fn locked_paragon_tab(f: &Frame<'_>, full: bool) -> bool {
    let (anchor, x, y) = if full {
        (Anchor::Center, 1280, 58)
    } else {
        (Anchor::Right, 2096, 145)
    };
    let red = |u| {
        let [r, g, b] = anchor.sample(f, u, y);
        r.saturating_sub(g.max(b)) >= 42
    };
    if !red(x - 139) || !red(x - 48) {
        return false;
    }
    let matches = |left: usize, top: usize, mask: &[u8], minimum: f32, dim: bool| {
        let width = mask.len() / 12;
        let mut samples = [0u8; 3 * 12 * 12];
        let cells = &mut samples[..mask.len()];
        for dx in [0, -1, 1] {
            for dy in [0, -1, 1] {
                for (i, v) in cells.iter_mut().enumerate() {
                    let u = left.wrapping_add_signed(dx) + (i % width) * 2;
                    let v0 = top.wrapping_add_signed(dy) + (i / width) * 2;
                    let sample = |u, v| u16::from(anchor.sample(f, u, v)[1]);
                    *v = ((sample(u, v0)
                        + sample(u + 1, v0)
                        + sample(u, v0 + 1)
                        + sample(u + 1, v0 + 1))
                        / 4) as u8;
                }
                let mean = cells.iter().map(|&v| usize::from(v)).sum::<usize>() / cells.len();
                if (if dim {
                    (28..=83).contains(&mean)
                } else {
                    mean >= 87
                }) && correlation(mask, cells).is_some_and(|v| v >= minimum)
                {
                    return true;
                }
            }
        }
        false
    };
    matches(x - 129, y - 11, &TREE_LABELS[..432], 0.50, false)
        && matches(x - 2, y - 9, &TREE_LABELS[432..720], 0.52, true)
        && matches(x + 94, y - 10, &TREE_LABELS[720..], 0.36, true)
}

/// Validate individual emblems at the measured bag pitch. Search only a
/// small local area; no allocation, image resize or full-frame scan.
pub(crate) fn bag_scores(f: &Frame<'_>) -> [Option<f32>; 5] {
    if !valid(f) {
        return [None; 5];
    }
    let shift = if shoulder_tabs(f) { 47. } else { 0. };
    bag_scores_at(f, shift)
}

pub(crate) fn bag_scores_at(f: &Frame<'_>, shift: f32) -> [Option<f32>; 5] {
    if !valid(f) {
        return [None; 5];
    }
    let s = f.height as f32 / 1440.;
    std::array::from_fn(|index| {
        let x = f.width as f32 - (347. + shift - 66. * index as f32) * s;
        let y = 927. * s;
        let template = &TABS[index * 289..(index + 1) * 289];
        let mut best = None;
        for dy in [-1., 0., 1.] {
            for dx in [-1., 0., 1.] {
                let mut patch = [0; 289];
                for (i, px) in patch.iter_mut().enumerate() {
                    let u = (x + dx + ((i % 17) as f32 - 8.) * 2.86 * s).floor() as i32;
                    let v = (y + dy + ((i / 17) as f32 - 8.) * 2.86 * s).floor() as i32;
                    if u < 0 || v < 0 || u >= f.width as i32 || v >= f.height as i32 {
                        return None;
                    }
                    *px = f.pixels[4 * (v as usize * f.width + u as usize) + 1];
                }
                if let Some(value) = correlation(template, &patch) {
                    best = Some(best.map_or(value, |old: f32| old.max(value)));
                }
            }
        }
        best
    })
}

pub(crate) fn bag_confirmed(f: &Frame<'_>) -> bool {
    bag_scores(f)
        .into_iter()
        .flatten()
        .filter(|&s| s >= 0.57)
        .count()
        >= 2
}

#[cfg(test)]
pub(crate) fn scaled_panel(
    input: &image::RgbaImage,
    anchor: Anchor,
    w: u32,
    h: u32,
) -> image::RgbaImage {
    assert_eq!(input.dimensions(), (2560, 1440));
    let x = match anchor {
        Anchor::Left => 0,
        Anchor::Right => 1600,
        Anchor::Center => 800,
    };
    let panel = image::imageops::crop_imm(input, x, 0, 960, 1440);
    let mut out = image::RgbaImage::new(w, h);
    let scaled =
        image::imageops::resize(&*panel, h * 2 / 3, h, image::imageops::FilterType::Triangle);
    let dx = match anchor {
        Anchor::Left => 0,
        Anchor::Right => w - scaled.width(),
        Anchor::Center => (w - scaled.width()) / 2,
    };
    image::imageops::replace(&mut out, &scaled, dx.into(), 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locked_level_needs_both_tab_names_and_the_dim_suffix() {
        use crate::paragon::CharacterTab;
        for full in [true, false] {
            let (x, y) = if full { (1280u32, 58) } else { (2096, 145) };
            let mut image = image::RgbaImage::new(2560, 1440);
            for u in x - 147..x - 38 {
                for v in y - 24..y + 23 {
                    image.put_pixel(u, v, image::Rgba([7, 12, 111, 255]));
                }
            }
            let recognized = |image: &image::RgbaImage| {
                let frame = Frame {
                    pixels: image.as_raw(),
                    width: 2560,
                    height: 1440,
                };
                matches!(frame.tree_tab(full), Some(CharacterTab::Skills(_)))
            };
            for (left, top, glyph, dim) in [
                (x - 129, y - 11, &TREE_LABELS[..432], false),
                (x - 2, y - 9, &TREE_LABELS[432..720], true),
                (x + 94, y - 10, &TREE_LABELS[720..], true),
            ] {
                assert!(!recognized(&image));
                let width = glyph.len() / 12;
                for j in 0..(48 * width) {
                    let u = j % (width * 2);
                    let v = j / (width * 2);
                    let a = glyph[v / 2 * width + u / 2];
                    let shade = if dim {
                        20 + a / 3
                    } else {
                        a.saturating_add(a / 2).saturating_add(19)
                    };
                    image.put_pixel(
                        left + u as u32,
                        top + v as u32,
                        image::Rgba([shade, shade, if dim { shade } else { shade.max(112) }, 255]),
                    );
                }
            }
            assert!(recognized(&image), "full={full}");
        }
    }

    #[test]
    fn same_height_different_width_keeps_distinct_origins() {
        assert_eq!(Anchor::Right.xy(3440, 1440, 2345, 927), (3225, 927));
        assert_eq!(Anchor::Left.xy(3440, 1440, 215, 450), (215, 450));
        assert_eq!(Anchor::Center.xy(3440, 1440, 1280, 900), (1720, 900));
        assert_eq!(Anchor::Right.xy(1920, 1080, 2200, 900), (1650, 675));
    }
    #[test]
    fn client_symbols_survive_window_and_wide_layouts() {
        let input = image::open("../../test/fixtures/gems/equipped-socket-helm.png")
            .unwrap()
            .into_rgba8();
        for (w, h) in [
            (2560, 1440),
            (3440, 1440),
            (1920, 1080),
            (1280, 720),
            (2560, 1351),
        ] {
            let mut im = image::RgbaImage::new(w, h);
            let scaled = image::imageops::resize(
                &input,
                h * 16 / 9,
                h,
                image::imageops::FilterType::Triangle,
            );
            image::imageops::overlay(
                &mut im,
                &scaled,
                i64::from(w) - i64::from(scaled.width()),
                0,
            );
            let frame = Frame {
                pixels: &im,
                width: w as usize,
                height: h as usize,
            };
            assert!(bag_confirmed(&frame), "{w}x{h} {:?}", bag_scores(&frame));
        }
        assert!(!bag_confirmed(&Frame {
            pixels: &vec![120; 1920 * 1080 * 4],
            width: 1920,
            height: 1080
        }));
    }
}
