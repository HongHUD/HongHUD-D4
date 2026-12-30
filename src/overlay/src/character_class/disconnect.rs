//! The modal art is shared. Only a complete match including both localized
//! lines may end a character session. Work on current BGRA client pixels.
use super::ClassFrame;
use image::{GrayAlphaImage, LumaA};
use std::{cell::RefCell, sync::LazyLock};

// Order in disconnect_templates. The two diamonds use the same frame.
static ART: LazyLock<[GrayAlphaImage; 9]> = LazyLock::new(|| {
    let mut data = include_bytes!("../../../../data/scene-disconnect.pack").as_slice();
    std::array::from_fn(|_| {
        let len = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        let (png, rest) = data[4..].split_at(len);
        data = rest;
        image::load_from_memory(png)
            .expect("embedded modal template")
            .into_luma_alpha8()
    })
});

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Crest,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Left,
    Right,
    Button,
    Title,
    Body,
}
use Part::*;
const PARTS: [Part; 10] = [
    Crest,
    Left,
    Right,
    Button,
    Title,
    Body,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
];
// A missing glyph must still fail even when its neighbours match. A whole
// line is more stable than any single rasterised ideograph.
const GLYPH_MIN: f32 = 0.65;
// Coordinate basis of the recorded modal artwork, not a game resolution.
const MODAL_WIDTH: i32 = 960;
const MODAL_HEIGHT: i32 = 1440;

impl Part {
    fn threshold(self) -> f32 {
        match self {
            Crest => 0.72,
            TopLeft | TopRight | BottomLeft | BottomRight => 0.68,
            Left | Right => 0.82,
            Button => 0.73,
            Title => 0.85,
            Body => 0.80,
        }
    }

    // Atlas index and nominal rectangle relative to the centred 960-unit modal.
    fn layout(self) -> (usize, i32, i32, i32, i32) {
        match self {
            Crest => (0, 388, 498, 187, 35),
            TopLeft => (1, 1, 495, 203, 174),
            TopRight => (2, 755, 495, 202, 173),
            BottomLeft => (3, 1, 769, 203, 174),
            BottomRight => (4, 754, 768, 203, 175),
            Left => (5, 63, 548, 24, 22),
            Right => (5, 870, 548, 24, 22),
            Button => (6, 390, 839, 180, 68),
            Title => (7, 320, 537, 320, 45),
            Body => (8, 215, 708, 530, 34),
        }
    }
    fn render(self, scale: f32, w: i32, h: i32, phase: (f32, f32)) -> GrayAlphaImage {
        let src = &ART[self.layout().0];
        let (sw, sh) = (src.width() as f32, src.height() as f32);
        let (width, height) = (w as f32, h as f32);
        GrayAlphaImage::from_fn(w as u32, h as u32, |x, y| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let (u, v) = match self {
                Button => {
                    // Preserve the side ornaments when stretching the centre.
                    if (x - width / 2.).abs() < 37. * scale && (y - height / 2.).abs() < 19. * scale
                    {
                        return LumaA([0, 0]);
                    }
                    let d = x.min(width - x);
                    let edge = 0.61 * scale;
                    let t = if d < 64. * edge {
                        d / edge
                    } else {
                        64. + (d - 64. * edge) * (sw / 2. - 64.) / (width / 2. - 64. * edge)
                    };
                    (if x < width / 2. { t } else { sw - t }, y * sh / height)
                }
                Title => {
                    // 100-em glyphs with extra tracking. The game rounds the advance
                    // independently of the size of the rendered ink.
                    let advance = (43. * scale).round();
                    let dx = x - 12.25 * scale - phase.0;
                    let cell = ((dx - 18. * scale) / advance).round();
                    let ink = (dx - cell * advance) / ((249.5 / 689.) * scale);
                    if !(0.0..7.0).contains(&cell) || !(-2.5..99.5).contains(&ink) {
                        return LumaA([255, 255]);
                    }
                    (
                        10. + ink + cell * 100.,
                        10. + (y - 5.5 * scale - phase.1) * 95. / (34. * scale),
                    )
                }
                Body => {
                    let advance = if scale == 1. {
                        25.92
                    } else {
                        (25.92 * scale).round()
                    };
                    (
                        10. + (x - 11.55 * scale - phase.0) * 100. / advance,
                        10. + (y - 4.55 * scale - phase.1) * 94. / (23.75 * scale),
                    )
                }
                _ => (x * sw / width, y * sh / height),
            };
            let mut p = image::imageops::interpolate_bilinear(
                src,
                (u - 0.5).clamp(0., sw - 1.),
                (v - 0.5).clamp(0., sh - 1.),
            )
            .unwrap();
            if self == Title {
                p.0[0] = 255 - p.0[0];
            }
            p
        })
    }
}

// Preserve the subpixel origin when the whole layout is scaled. Filtering a
// tightly cropped template in isolation would round its two edges differently.
fn scaled(part: Part, height: i32) -> (i32, i32, GrayAlphaImage) {
    let (_, x, y, w, h) = part.layout();
    // The recorded reference never changes with client dimensions. Avoid
    // rerendering every unscaled pixel on each resize.
    static REFERENCES: LazyLock<[GrayAlphaImage; PARTS.len()]> = LazyLock::new(|| {
        PARTS.map(|p| {
            let (_, _, _, w, h) = p.layout();
            p.render(1., w, h, (0., 0.))
        })
    });
    let src = &REFERENCES[PARTS.iter().position(|&v| v == part).unwrap()];
    if height == MODAL_HEIGHT {
        return (x, y, src.clone());
    }
    let sx = (height * 2 / 3) as f32 / MODAL_WIDTH as f32;
    let sy = height as f32 / MODAL_HEIGHT as f32;
    let (x0, y0) = (
        (x as f32 * sx).floor() as i32,
        (y as f32 * sy).floor() as i32,
    );
    let axis = |pos: i32, origin: i32, s: f32| {
        let center = (pos as f32 + 0.5) / s - origin as f32 - 0.5;
        let radius = (1. / s).max(1.);
        ((center - radius).ceil() as i32..=(center + radius).floor() as i32)
            .map(move |i| (i, 1. - (i as f32 - center).abs() / radius))
    };
    let dst = GrayAlphaImage::from_fn(
        (w as f32 * sx).ceil() as u32 + 1,
        (h as f32 * sy).ceil() as u32 + 1,
        |i, j| {
            let (mut a, mut l, mut sum) = (0., 0., 0.);
            for (v, wy) in axis(y0 + j as i32, y, sy) {
                for (u, wx) in axis(x0 + i as i32, x, sx) {
                    let weight = wx * wy;
                    sum += weight;
                    if let Some(&LumaA([value, alpha])) = src.get_pixel_checked(u as u32, v as u32)
                    {
                        a += weight * alpha as f32;
                        l += weight * alpha as f32 * value as f32;
                    }
                }
            }
            LumaA([(l / a.max(1.)).round() as u8, (a / sum).round() as u8])
        },
    );
    (x0, y0, dst)
}
type Offset = (i32, i32);
#[derive(Default, Clone, Copy)]
struct Stats {
    n: i64,
    a: i64,
    b: i64,
    aa: i64,
    bb: i64,
    ab: i64,
}
impl Stats {
    fn add(&mut self, a: i64, b: i64) {
        self.n += 1;
        self.a += a;
        self.b += b;
        self.aa += a * a;
        self.bb += b * b;
        self.ab += a * b;
    }
    fn score(self) -> f32 {
        let Self {
            n,
            a,
            b,
            aa,
            bb,
            ab,
        } = self;
        let (va, vb) = (n * aa - a * a, n * bb - b * b);
        if va <= 0 || vb <= 0 {
            return 0.;
        }
        (n * ab - a * b) as f32 / (va as f32 * vb as f32).sqrt()
    }
}
fn luminance(p: &[u8]) -> i64 {
    (29 * p[0] as i64 + 150 * p[1] as i64 + 77 * p[2] as i64 + 128) >> 8
}

struct Patch {
    origin: Offset,
    size: Offset,
    // Frame byte offset, template luma, optional glyph index. Transparent
    // atlas pixels never vote. The punctuation still contributes to the line.
    pixels: Vec<(usize, u8, u8)>,
    count: usize,
}
impl Patch {
    fn new(f: ClassFrame, part: Part, variant: Option<Variant>) -> Self {
        let h = f.height as i32;
        let s = h as f32 / MODAL_HEIGHT as f32;
        let panel = (f.width as i32 - h * 2 / 3) / 2;
        let (x, y, image) = if let Some(((dw, dh), phase)) = variant {
            let (_, x, y, w, v) = part.layout();
            let px = |n: i32| (n as f32 * s).round() as i32;
            (px(x), px(y), part.render(s, px(w) + dw, px(v) + dh, phase))
        } else {
            scaled(part, h)
        };
        let count = match part {
            Title => 7,
            Body => 18,
            _ => 0,
        };
        let mut pixels = Vec::new();
        for (u, v, &LumaA([value, alpha])) in image.enumerate_pixels() {
            if alpha < 240 {
                continue;
            }
            let glyph = match part {
                Title => {
                    let pitch = if variant.is_some() {
                        (43. * s).round()
                    } else {
                        43. * s
                    };
                    ((u as f32 - 10. * s) / pitch).clamp(0., 6.) as u8
                }
                Body => {
                    let pitch = if variant.is_some() {
                        (25.92 * s).round()
                    } else {
                        25.92 * s
                    };
                    let cell = (u as f32 - 10.5 * s) / pitch;
                    // Skip the narrower colon and space between the clauses.
                    if cell < 7. {
                        cell.max(0.) as u8
                    } else if (7.54..18.54).contains(&cell) {
                        (cell - 0.54) as u8
                    } else {
                        18
                    }
                }
                _ => 0,
            };
            pixels.push((4 * (v as usize * f.width + u as usize), value, glyph));
        }
        Self {
            origin: (panel + x, y),
            size: (image.width() as i32, image.height() as i32),
            pixels,
            count,
        }
    }
    fn at<'a>(&self, f: ClassFrame<'a>, (dx, dy): Offset) -> Option<&'a [u8]> {
        let (x, y) = (self.origin.0 + dx, self.origin.1 + dy);
        if x < 0 || y < 0 || x + self.size.0 > f.width as i32 || y + self.size.1 > f.height as i32 {
            return None;
        }
        Some(&f.pixels[4 * (y as usize * f.width + x as usize)..])
    }
    fn score(&self, f: ClassFrame, offset: Offset) -> f32 {
        let Some(p) = self.at(f, offset) else {
            return 0.;
        };
        // Uniform thinning only for early rejection. The final score uses
        // every covered pixel, regardless of the size of the artwork.
        let mut quick = Stats::default();
        for &(i, t, _) in self.pixels.iter().step_by((self.pixels.len() / 48).max(1)) {
            quick.add(luminance(&p[i..]), t as i64);
        }
        if quick.score() < 0.4 {
            return 0.;
        }
        let mut all = Stats::default();
        for &(i, t, _) in &self.pixels {
            all.add(luminance(&p[i..]), t as i64);
        }
        all.score()
    }
    fn letters(&self, f: ClassFrame, at: Offset) -> bool {
        if self.count == 0 {
            return true;
        }
        let Some(p) = self.at(f, at) else {
            return false;
        };
        let mut cells = [Stats::default(); 19];
        for &(i, t, g) in &self.pixels {
            cells[g as usize].add(luminance(&p[i..]), t as i64);
        }
        // The full line has already passed. Check every ideograph so that a
        // missing or substituted character cannot hide in a high average.
        let mut passed = cells.map(|c| c.score() >= GLYPH_MIN);
        // Fractional advances can move a stroke across the pixel centre.
        // Recheck only affected cells, at most half a pixel either way.
        for delta in [-1, 1] {
            if passed[..self.count].iter().all(|&ok| ok) {
                return true;
            }
            let mut shifted = [Stats::default(); 19];
            for &(i, t, g) in &self.pixels {
                if !passed[g as usize] {
                    let j = i.saturating_add_signed(delta * 4);
                    if j + 3 > p.len() || i / (4 * f.width) != j / (4 * f.width) {
                        continue;
                    }
                    shifted[g as usize].add(luminance(&p[i..]) + luminance(&p[j..]), t as i64);
                }
            }
            for (ok, c) in passed.iter_mut().zip(shifted) {
                *ok |= c.score() >= GLYPH_MIN;
            }
        }
        passed[..self.count].iter().all(|&ok| ok)
    }
    fn find(&self, f: ClassFrame, center: Offset, r: i32, threshold: f32) -> Option<Offset> {
        for d in 0..=r {
            for y in -d..=d {
                for x in -d..=d {
                    if x.abs() != d && y.abs() != d {
                        continue;
                    }
                    let pos = (center.0 + x, center.1 + y);
                    if self.score(f, pos) >= threshold && self.letters(f, pos) {
                        return Some(pos);
                    }
                }
            }
        }
        None
    }
}

// Rounding may move the edges by one pixel. Vary the subpixel phase of
// text separately, keeping each line and its tracking intact.
type Variant = (Offset, (f32, f32));
const PHASES: [Variant; 4] = [
    ((0, 0), (0., 0.)),
    ((0, 0), (0.5, 0.)),
    ((0, 0), (0., 0.5)),
    ((0, 0), (0.5, 0.5)),
];

fn variants(part: Part, height: i32) -> ([Variant; 4], usize) {
    if matches!(part, Title | Body) {
        return (PHASES, PHASES.len());
    }
    // Rounding the endpoints of a stretched control gives floor or ceil of
    // the span. Avoid building impossible sizes and handle both axes rounding
    // in the same direction. The scaled reference occupies slot zero.
    let (_, _, _, w, h) = part.layout();
    let other = |span: i32| {
        let n = span * height;
        let rounded = (span as f32 * (height as f32 / MODAL_HEIGHT as f32)).round() as i32;
        n / MODAL_HEIGHT + (n + MODAL_HEIGHT - 1) / MODAL_HEIGHT - 2 * rounded
    };
    let (dx, dy) = (other(w), other(h));
    let mut values = [((0, 0), (0., 0.)); 4];
    // At one-to-one scale the reference already uses the unfiltered artwork.
    let mut count = usize::from(height != MODAL_HEIGHT);
    for (active, delta) in [
        (dy != 0, (0, dy)),
        (dx != 0, (dx, 0)),
        (dx != 0 && dy != 0, (dx, dy)),
    ] {
        if active {
            values[count].0 = delta;
            count += 1;
        }
    }
    (values, count)
}

// Reserve eight headers per part, with at most five in use. The largest
// native width is 530 and height 175 in 1440-high units. Even with both
// edges rounded outward at D3D11's 16384 texel limit they fit in 13 and
// 11 bits. Preserve all eight luma bits and the original iteration order.
pub(super) fn templates(f: ClassFrame, words: &mut Vec<u32>) {
    // Horizontal centring belongs to this frame, never to the height-keyed
    // texture table. The CPU path retains absolute client coordinates.
    let panel = (f.width as i32 - f.height as i32 * 2 / 3) / 2;
    for (index, part) in PARTS.into_iter().enumerate() {
        let (variants, count) = variants(part, f.height as i32);
        for (n, variant) in std::iter::once(None)
            .chain(variants[..count].iter().copied().map(Some))
            .enumerate()
        {
            let p = Patch::new(f, part, variant);
            let k = 48 + (index * 8 + n) * 5;
            // A WGC source may include the frame and title bar. Check
            // against the client before sampling any nearby offset.
            words.push((p.size.0 as u32) | ((p.size.1 as u32) << 16));
            let start = words.len() as u32;
            words[k..k + 5].copy_from_slice(&[
                start,
                p.pixels.len() as u32,
                (p.origin.0 - panel) as u32,
                p.origin.1 as u32,
                part.threshold().to_bits(),
            ]);
            for &(i, t, _) in &p.pixels {
                let (x, y) = (i / 4 % f.width, i / 4 / f.width);
                debug_assert!(x < (1 << 13) && y < (1 << 11));
                words.push(x as u32 | ((y as u32) << 13) | (u32::from(t) << 24));
            }
            if p.count > 0 {
                // A second ordering lets a group reduce all glyphs in parallel.
                let table = words.len();
                words.resize(table + p.count + 1, 0);
                for glyph in 0..p.count {
                    words[table + glyph] = words.len() as u32;
                    for (i, &(_, _, g)) in p.pixels.iter().enumerate() {
                        if g as usize == glyph {
                            words.push(words[start as usize + i]);
                        }
                    }
                }
                words[table + p.count] = words.len() as u32;
            }
        }
    }
}

#[test]
fn gpu_template_offsets_fit_all_d3d11_texture_extents() {
    use windows::Win32::Graphics::Direct3D11::D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION;
    // Dimensions only: cover both the filtered reference's extra edge and
    // each rounded variant. This test does not synthesize a game frame.
    for height in 1080..=D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION as i32 {
        let sx = (height * 2 / 3) as f32 / MODAL_WIDTH as f32;
        let sy = height as f32 / MODAL_HEIGHT as f32;
        for part in PARTS {
            let (_, _, _, w, h) = part.layout();
            let check = |width: i32, rows: i32| {
                assert!((1..=8192).contains(&width) && (1..=2048).contains(&rows));
            };
            check((w as f32 * sx).ceil() as i32 + 1, (h as f32 * sy).ceil() as i32 + 1);
            let (all, count) = variants(part, height);
            for &((dx, dy), _) in &all[..count] {
                check((w as f32 * sy).round() as i32 + dx, (h as f32 * sy).round() as i32 + dy);
            }
        }
    }
}

#[test]
fn modal_sizes_cover_rounded_spans_without_duplicates() {
    for h in 360..=4320 {
        for part in PARTS {
            if matches!(part, Title | Body) {
                continue;
            }
            let (_, _, _, w, d) = part.layout();
            let (items, count) = variants(part, h);
            let round = |v| (v as f32 * (h as f32 / MODAL_HEIGHT as f32)).round() as i32;
            let extents = |n| {
                [
                    n * h / MODAL_HEIGHT,
                    (n * h + MODAL_HEIGHT - 1) / MODAL_HEIGHT,
                ]
            };
            for x in extents(w) {
                for y in extents(d) {
                    let matched = items[..count]
                        .iter()
                        .filter(|((dx, dy), _)| (round(w) + dx, round(d) + dy) == (x, y))
                        .count();
                    assert_eq!(
                        matched + usize::from(h == MODAL_HEIGHT),
                        1,
                        "{part:?} @ {h}"
                    );
                }
            }
        }
    }
}

#[derive(Default)]
struct Search {
    // Index zero is the scaled layout. Build native variants only on demand.
    templates: [Option<Patch>; 1 + PHASES.len()],
    last: Option<(usize, Offset)>,
}
impl Search {
    fn locate(
        &mut self,
        f: ClassFrame,
        part: Part,
        mut center: Offset,
        native_first: bool,
    ) -> Option<(usize, Offset)> {
        if let Some((n, pos)) = self.last {
            let patch = self.templates[n].as_ref()?;
            if (part == Crest || (pos.0 - center.0).abs() <= 3 && (pos.1 - center.1).abs() <= 3)
                && patch.score(f, pos) >= part.threshold()
                && patch.letters(f, pos)
            {
                return self.last;
            }
        }
        if part == Crest {
            let crest = self.templates[0].get_or_insert_with(|| Patch::new(f, part, None));
            // This only locates candidates. Require a full-strength match below.
            center = crest.find(f, (0, 0), 12, 0.60)?;
        }
        let (variants, count) = variants(part, f.height as i32);
        // The crest indicates which layout to try first, never which to accept.
        for i in 0..=count {
            let n = if native_first {
                (i + 1) % (count + 1)
            } else {
                i
            };
            let patch = self.templates[n].get_or_insert_with(|| {
                let variant = n.checked_sub(1).map(|v| variants[v]);
                Patch::new(f, part, variant)
            });
            if let Some(pos) = patch.find(f, center, 3, part.threshold()) {
                self.last = Some((n, pos));
                return self.last;
            }
        }
        None
    }
}

#[derive(Default)]
struct Detector {
    size: (usize, usize),
    searches: [Search; PARTS.len()],
}
impl Detector {
    fn detects(&mut self, f: ClassFrame) -> bool {
        if self.size != (f.width, f.height) {
            *self = Self {
                size: (f.width, f.height),
                ..Self::default()
            };
        }
        let mut center = (0, 0);
        let mut native = false;
        for (part, search) in PARTS.into_iter().zip(&mut self.searches) {
            let Some((variant, pos)) = search.locate(f, part, center, native) else {
                return false;
            };
            if part == Crest {
                center = pos;
                native = variant != 0;
            }
        }
        true
    }
}
impl ClassFrame<'_> {
    pub(crate) fn disconnected(self) -> bool {
        if let Some(gpu) = self.gpu {
            return gpu.disconnect;
        }
        if self.width < self.height * 2 / 3 {
            return false;
        }
        thread_local! {static CACHE:RefCell<Detector>=RefCell::new(Detector::default());}
        CACHE.with(|c| c.borrow_mut().detects(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifted_modal_requires_all_art_and_each_ideograph_on_every_frame() {
        let mut image = image::open("../../test/fixtures/realms/network-dialog.png")
            .unwrap()
            .into_rgba8();
        for p in image.pixels_mut() {
            p.0.swap(0, 2);
        }
        let read = |buf: &[u8]| ClassFrame::new(buf, 2560, 1440).unwrap().disconnected();
        let mut pixels = image.into_raw();
        assert!(read(&pixels));
        // Move the whole dialog, without changing the size of the client.
        pixels.rotate_right(4 * (2560 * 6 + 9));
        assert!(read(&pixels));
        for (x, y, w, h, fill) in [
            (1188, 498, 187, 34, 25), // crest
            (801, 495, 203, 174, 25),
            (1555, 495, 202, 173, 25),
            (801, 769, 203, 174, 25),
            (1554, 768, 203, 175, 25),
            (1670, 548, 24, 22, 168), // right diamond
            (1190, 839, 180, 68, 30), // accept
            (1346, 540, 35, 40, 170), // title
            (1026, 711, 25, 28, 27),  // first body character, outside the old four glyphs
            (1378, 710, 28, 30, 27),
        ] {
            let mut hidden = pixels.clone();
            for row in y + 6..y + 6 + h {
                let start = 4 * (row * 2560 + x + 9);
                hidden[start..start + 4 * w].fill(fill);
            }
            assert!(!read(&hidden), "hidden at {x},{y}");
            assert!(read(&pixels));
        }
        // Clipped or flat frames cannot borrow any part of the previous verdict.
        for (w, h) in [(320, 240), (480, 1440), (720, 1080), (1920, 1080)] {
            assert!(!ClassFrame::new(&vec![0; w * h * 4], w, h)
                .unwrap()
                .disconnected());
        }
        assert!(read(&pixels));
    }
    #[test]
    fn subpixel_shift_accepts_both_lines_but_cannot_hide_a_missing_character() {
        let mut image = image::open("../../test/fixtures/realms/network-dialog.png")
            .unwrap()
            .into_rgba8();
        for p in image.pixels_mut() {
            p.0.swap(0, 2);
        }
        let (w, h) = (2560, 1440);
        let read = |data: &[u8]| ClassFrame::new(data, w, h).unwrap().disconnected();
        let src = image.into_raw();
        let mut filtered = src.clone();
        for y in 480..960 {
            for i in 4 * (y * w + 780)..4 * (y * w + 1780) {
                filtered[i] = ((src[i] as u16
                    + src[i - 4] as u16
                    + src[i - 4 * w] as u16
                    + src[i - 4 * w - 4] as u16)
                    / 4) as u8;
            }
        }
        assert!(read(&filtered));
        // Erase each ideograph in turn with the local background. A good
        // whole-line score or the previously accepted position cannot rescue it.
        for i in 0..25 {
            let (x, y, width, height, value) = if i < 7 {
                (1130 + 43 * i, 540, 38, 39, 170)
            } else {
                (
                    1026 + 26 * (i - 7) + if i >= 14 { 14 } else { 0 },
                    709,
                    26,
                    31,
                    27,
                )
            };
            let mut missing = filtered.clone();
            for row in y..y + height {
                let start = 4 * (row * w + x);
                missing[start..start + 4 * width].fill(value);
            }
            assert!(!read(&missing), "missing ideograph {i}");
        }
        assert!(read(&filtered));
    }
}
