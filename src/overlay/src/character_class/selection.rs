//! Character-selection evidence, sampled in the native BGRA client area.
//! Offsets in the layout below bound searches at 1440 UI height. A cached
//! location only changes search order: it never carries a verdict across frames.
use super::ClassFrame;
use std::cell::RefCell;

const ART: &[u8; 2 * (15 * 58 + 96 * 98 + 57 * 11 + 165 * 111)] =
    include_bytes!("../../../../data/scene-selection.bin");
type Point = (usize, usize);

#[derive(Clone, Copy)]
enum Channel {
    Green,
    Red,
    Divider,
}
impl Channel {
    fn read(self, p: &[u8]) -> i32 {
        match self {
            Self::Green => p[1] as i32,
            Self::Red => p[2] as i32,
            // Suppress warm detail behind the translucent ornament.
            Self::Divider => (p[0] as i32 - 2 * p[2] as i32 / 5).max(0),
        }
    }
}

struct Patch {
    w: usize,
    h: usize,
    channel: Channel,
    samples: Vec<(usize, i32)>,
    extremes: [(usize, usize); 4],
}
impl Patch {
    fn new(
        frame: ClassFrame,
        raw: &[u8],
        size: Point,
        channel: Channel,
        mask: bool,
        fade: bool,
    ) -> Self {
        let (w, h) = (frame.px(size.0), frame.px(size.1));
        let (sw, sh) = size;
        let mut samples = Vec::new();
        // For a reduced patch the footprint can span several source texels.
        // Filter first so a thin rim is not aliased to a single bright texel.
        let src = image::GrayImage::from_raw(sw as u32, sh as u32, raw.to_vec()).unwrap();
        let image = image::imageops::resize(
            &src,
            w as u32,
            h as u32,
            image::imageops::FilterType::Triangle,
        );
        // Stratify both axes including the outer seam. Exclude the focus
        // strokes and reorder button when comparing the interior.
        let (cols, rows) = (w.min(24), h.min(24));
        for j in 0..rows {
            let y = j * (h - 1) / (rows - 1).max(1);
            for i in 0..cols {
                let x = i * (w - 1) / (cols - 1).max(1);
                if mask && (y < frame.px(9) || y >= h - frame.px(9) || x >= w * 2 / 3) {
                    continue;
                }
                let mut value = image.as_raw()[y * w + x] as f32;
                if fade {
                    value *= 1. - 0.6 * (y as f32 + 0.5) / h as f32;
                }
                samples.push((4 * (y * frame.width + x), value.round() as i32));
            }
        }
        // Spread the quick rejection samples across the whole patch.
        let n = samples.len();
        for i in 0..n.min(24) {
            // A fixed column can be entirely transparent on one side.
            let start = i * n / 24;
            samples.swap(i, start + (i * 7) % (n / 24).max(1));
        }
        // Compare high and low intensity quantiles of this particular template
        // to cheaply skip flat backgrounds before evaluating correlation.
        let mut ranked = samples.clone();
        ranked.sort_unstable_by_key(|&(_, value)| value);
        let extremes = std::array::from_fn(|i| {
            let k = (2 * i + 1) * n / 64;
            (ranked[n - 1 - k].0, ranked[k].0)
        });
        Self {
            extremes,
            w,
            h,
            channel,
            samples,
        }
    }
    fn red_contrast(&self, f: ClassFrame, (x, y): Point, n: usize) -> f32 {
        if x + self.w > f.width || y + self.h > f.height {
            return 0.;
        }
        let p = &f.pixels[4 * (y * f.width + x)..];
        let n = n.min(self.samples.len());
        let mut sum = 0;
        for &(i, _) in &self.samples[..n] {
            sum += p[i + 2] as i32 - p[i].max(p[i + 1]) as i32;
        }
        sum as f32 / n as f32
    }
    fn score(&self, f: ClassFrame, (x, y): Point) -> f32 {
        if x + self.w > f.width || y + self.h > f.height {
            return 0.;
        }
        let p = &f.pixels[4 * (y * f.width + x)..];
        let delta: i32 = self
            .extremes
            .iter()
            .map(|&(hi, lo)| self.channel.read(&p[hi..]) - self.channel.read(&p[lo..]))
            .sum();
        if delta < 6 {
            return 0.;
        }
        let (mut a, mut b, mut aa, mut bb, mut ab) = (0, 0, 0, 0, 0);
        let correlation = |n: i32, a: i32, b: i32, aa: i32, bb: i32, ab: i32| {
            let var = |sum: i32, sq: i32| sq as f32 - (sum as f32) * (sum as f32) / n as f32;
            let (va, vb) = (var(a, aa), var(b, bb));
            if va < 6.25 * n as f32 || vb <= 0. {
                return 0.;
            }
            (ab as f32 - a as f32 * b as f32 / n as f32) / (va * vb).sqrt()
        };
        for (i, &(offset, t)) in self.samples.iter().enumerate() {
            let v = self.channel.read(&p[offset..]);
            a += v;
            b += t;
            aa += v * v;
            bb += t * t;
            ab += v * t;
            if i == 23 && correlation(24, a, b, aa, bb, ab) < 0.35 {
                return 0.;
            }
        }
        correlation(self.samples.len() as i32, a, b, aa, bb, ab)
    }
}

// Hover, selected and faded rows share a vertical gradient. Compare the
// horizontal texture within the same mask, excluding focus and reorder art.
struct RowDetail(Vec<(usize, usize, i32, i32)>);
impl RowDetail {
    fn new(f: ClassFrame, selected: &Patch, hover: &Patch) -> Self {
        let mut samples: Vec<_> = selected
            .samples
            .iter()
            .zip(&hover.samples)
            .map(|(&(i, a), &(j, b))| {
                debug_assert_eq!(i, j);
                (i, a, b)
            })
            .collect();
        samples.sort_unstable_by_key(|s| s.0);
        Self(
            samples
                .windows(2)
                .filter_map(|pair| {
                    let (i, a, b) = pair[0];
                    let (j, c, d) = pair[1];
                    (i / (4 * f.width) == j / (4 * f.width)).then_some((i, j, a - c, b - d))
                })
                .collect(),
        )
    }
    fn scores(&self, f: ClassFrame, (x, y): Point) -> (f32, f32) {
        let p = &f.pixels[4 * (y * f.width + x) + 2..];
        let (mut xx, mut aa, mut bb, mut xa, mut xb) = (0, 0, 0, 0, 0);
        for &(i, j, a, b) in &self.0 {
            let d = p[i] as i32 - p[j] as i32;
            xx += d * d;
            aa += a * a;
            bb += b * b;
            xa += d * a;
            xb += d * b;
        }
        // Cosine similarity of the differences is a separate veto on
        // ambiguous rows, never a replacement for the overall texture match.
        let score = |cross: i32, norm: i32| cross as f32 / (xx as f32 * norm as f32).max(1.).sqrt();
        (score(xa, aa), score(xb, bb))
    }
    fn selected(&self, f: ClassFrame, (x, y): Point, floor: f32) -> bool {
        // The row edges and the interior can round to adjacent pixels. Give
        // both alternatives the same search area so hover cannot lose by phase.
        // The complete row search is inset from every client edge.
        debug_assert!(x > 0 && y > 0 && x + f.px(165) < f.width && y + f.px(111) < f.height);
        let (mut selected, mut hover) = (0f32, 0f32);
        for v in y - 1..=y + 1 {
            for u in x - 1..=x + 1 {
                let (a, b) = self.scores(f, (u, v));
                selected = selected.max(a);
                hover = hover.max(b);
            }
        }
        selected >= floor && selected >= hover + 0.07
    }
}

struct Detector {
    size: Point,
    tab: [Patch; 2],
    play: [Patch; 2],
    divider: [Patch; 2],
    row: Patch,
    faded: Patch,
    inner: Patch,
    detail: RowDetail,
    last: [Option<Point>; 4],
}
impl Detector {
    fn new(f: ClassFrame) -> Self {
        let mut data = ART.as_slice();
        let mut take = |w, h, channel| {
            let (a, b) = data.split_at(w * h);
            data = b;
            Patch::new(f, a, (w, h), channel, false, false)
        };
        let tab = std::array::from_fn(|_| take(15, 58, Channel::Green));
        let play = std::array::from_fn(|_| take(96, 98, Channel::Red));
        let divider = std::array::from_fn(|_| take(57, 11, Channel::Divider));
        let (selected, other) = data.split_at(165 * 111);
        let row = |bytes, mask, fade| Patch::new(f, bytes, (165, 111), Channel::Red, mask, fade);
        let inner = row(selected, true, false);
        let detail = RowDetail::new(f, &inner, &row(other, true, false));
        Self {
            size: (f.width, f.height),
            tab,
            play,
            divider,
            row: row(selected, false, false),
            faded: row(selected, false, true),
            inner,
            detail,
            last: [None; 4],
        }
    }

    fn detects(&mut self, f: ClassFrame) -> bool {
        let w = f.width;
        let h = f.height;
        let s = |v| f.px(v);
        let [tab, play, divider, row] = &mut self.last;
        // A small tab loses more contrast than the large button under filtering.
        // Keep independent floors on BOTH sides as well as a pair average.
        let pair = |p: Point, parts: &[Patch; 2], distance, slack, floor: f32, mean: f32| {
            let left = parts[0].score(f, p);
            if left < floor {
                return false;
            }
            let x = p.0 + s(distance);
            let dx = s(slack);
            (x.saturating_sub(dx)..=x + dx).any(|u| {
                (p.1.saturating_sub(1)..=p.1 + 1).any(|y| {
                    let right = parts[1].score(f, (u, y));
                    right >= floor && left + right >= 2. * mean
                })
            })
        };
        // At half scale the thin trim is only eight pixels across. A half-pixel
        // translation costs more there than on the full-size artwork.
        let detail = (self.tab[0].w as f32 / 15.).clamp(0.5, 1.);
        let tab_mean = 0.70 + 0.16 * (detail - 0.5);
        // 1 AND 2 AND (3 OR 4). Creating a character may be unavailable.
        if !find(
            tab,
            (w / 2 - s(220), s(14)),
            (w / 2 - s(470), 0),
            (w / 2 + s(30), s(96)),
            |p| pair(p, &self.tab, 148, 8, 0.66, tab_mean),
        ) || !find(
            play,
            (w - s(554), h - s(257)),
            (w - s(710), h - s(385)),
            (w - s(465), h - s(130)),
            |p| {
                pair(p, &self.play, 368, 6, 0.74, 0.82)
                    && self.play[0].red_contrast(f, p, self.play[0].samples.len()) > 12.
            },
        ) {
            return false;
        }

        let ornament = |p| self.divider.iter().any(|part| part.score(f, p) >= 0.78);
        let selected_row = |p| {
            if self.inner.red_contrast(f, p, 8) <= 16. {
                return false;
            }
            let full = self.row.score(f, p).max(self.faded.score(f, p));
            if full >= 0.85 || self.inner.score(f, p) >= 0.84 {
                self.detail.selected(f, p, 0.32)
            } else {
                // A resampled edge may straddle two pixels. Require much
                // stronger interior evidence before accepting a weaker frame.
                self.row.w < 165 && full >= 0.68 && self.detail.selected(f, p, 0.48)
            }
        };
        // Check BOTH cached alternatives before launching either search.
        if divider.is_some_and(ornament) || row.is_some_and(selected_row) {
            return true;
        }
        *divider = None;
        *row = None;
        find(
            divider,
            (w / 2 - s(30), h - s(317)),
            (w / 2 - s(170), h - s(492)),
            (w / 2 + s(113), h - s(190)),
            ornament,
        ) || find(
            row,
            (s(491), s(935)),
            (s(390), s(660)),
            (s(575), h - s(220)),
            selected_row,
        )
    }
}
// GPU headers 0..9 use the very same sampled masks and rejection pairs.
pub(super) fn templates(f: ClassFrame, words: &mut Vec<u32>) {
    let d = Detector::new(f);
    let xy = |i: usize| ((i / 4 / f.width) << 16 | (i / 4 % f.width)) as u32;
    let patches = d
        .tab
        .iter()
        .chain(&d.play)
        .chain(&d.divider)
        .chain([&d.row, &d.faded, &d.inner]);
    for (i, patch) in patches.enumerate() {
        let start = words.len() as u32;
        words[4 * i..4 * i + 4].copy_from_slice(&[
            start,
            patch.samples.len() as u32,
            patch.w as u32,
            patch.h as u32,
        ]);
        for &(hi, lo) in &patch.extremes {
            words.extend([xy(hi), xy(lo)]);
        }
        for &(k, value) in &patch.samples {
            words.extend([xy(k), value as u32]);
        }
    }
    words[36] = words.len() as u32;
    words[37] = d.detail.0.len() as u32;
    for (i, j, a, b) in d.detail.0 {
        words.extend([xy(i), xy(j), a as u32, b as u32]);
    }
}

// Visit the nominal footprint first. Keep the same search bounds for
// shifted layouts, including controller navigation and different row indices.
fn find(
    last: &mut Option<Point>,
    hint: Point,
    from: Point,
    to: Point,
    test: impl Fn(Point) -> bool,
) -> bool {
    if last.is_some_and(&test) {
        return true;
    }
    // Interleave rows above and below the hint. Scan each row from the
    // expected column outwards without testing positions outside the bounds.
    for d in 0..=(to.1 - hint.1).max(hint.1 - from.1) {
        let above = hint.1.checked_sub(d).filter(|&y| y >= from.1);
        let below = (d != 0 && hint.1 + d <= to.1).then_some(hint.1 + d);
        for y in above.into_iter().chain(below) {
            let mut xs = (hint.0..=to.0).chain((from.0..hint.0).rev());
            if let Some(x) = xs.find(|&x| test((x, y))) {
                *last = Some((x, y));
                return true;
            }
        }
    }
    *last = None;
    false
}
impl ClassFrame<'_> {
    fn px(self, n: usize) -> usize {
        (self.height * n + 720) / 1440
    }
    pub(crate) fn character_selection(self) -> bool {
        if let Some(gpu) = self.gpu {
            return gpu.selection;
        }
        // A cheap rejection pass keeps texture search off the normal gameplay path.
        let (w, h) = (self.width, self.height);
        if w < h {
            return false;
        }
        let step = self.px(12).max(1);
        // Reject scattered red highlights: both controls have a broad red
        // fill. The grid scales with the client, independent of cursor position.
        let red_area = |x0, x1, y0, y1, min_width, min_height| {
            let mut rows = 0;
            for y in (y0..y1).step_by(step) {
                let mut width = 0;
                for x in (x0..x1).step_by(step) {
                    let p = &self.pixels[4 * (y * w + x)..];
                    if p[2].saturating_sub(p[0].max(p[1])) >= 32 {
                        width += 1;
                        if width >= min_width {
                            break;
                        }
                    }
                }
                if width >= min_width {
                    rows += 1;
                } else {
                    rows = 0;
                }
                if rows >= min_height {
                    return true;
                }
            }
            false
        };
        if !red_area(
            w / 2 - self.px(450),
            w / 2 + self.px(180),
            0,
            self.px(150),
            5,
            2,
        ) || !red_area(
            w - self.px(650),
            w - self.px(100),
            h - self.px(365),
            h - self.px(100),
            9,
            4,
        ) {
            return false;
        }
        thread_local! {static CACHE:RefCell<Option<Detector>>=const {RefCell::new(None)};}
        CACHE.with_borrow_mut(|slot| {
            if slot.as_ref().is_none_or(|c| c.size != (w, h)) {
                *slot = Some(Detector::new(self));
            }
            slot.as_mut().unwrap().detects(self)
        })
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    pub(crate) fn draw(
        buf: &mut [u8],
        width: usize,
        shift: usize,
        divider: bool,
        row: Option<bool>,
    ) {
        let height = buf.len() / width / 4;
        let s = |v: usize| (v * height + 720) / 1440;
        let mut source = ART.as_slice();
        let mut stamp = |w, h, x, y, channel: Channel, show: bool| {
            let (raw, next) = source.split_at(w * h);
            source = next;
            if !show {
                return;
            }
            let im = image::GrayImage::from_raw(w as u32, h as u32, raw.to_vec()).unwrap();
            let scaled = image::imageops::resize(
                &im,
                s(w) as u32,
                s(h) as u32,
                image::imageops::FilterType::Triangle,
            );
            for (u, v, px) in scaled.enumerate_pixels() {
                let off = 4 * ((y + v as usize) * width + x + u as usize);
                let value = px.0[0];
                let rgb = match channel {
                    Channel::Green => [15, value, 12],
                    Channel::Red => [0, 0, value],
                    Channel::Divider => [22 + value / 2, 0, 0],
                };
                buf[off..off + 3].copy_from_slice(&rgb);
            }
        };
        let tab = width / 2 - s(230) + shift;
        stamp(15, 58, tab, s(15), Channel::Green, true);
        stamp(15, 58, tab + s(148), s(15), Channel::Green, true);
        let play = width - s(554) + shift;
        stamp(96, 98, play, s(1183), Channel::Red, true);
        stamp(96, 98, play + s(368), s(1183), Channel::Red, true);
        stamp(
            57,
            11,
            width / 2 - s(28) + shift,
            s(1141),
            Channel::Divider,
            divider,
        );
        stamp(57, 11, 0, 0, Channel::Divider, false);
        stamp(165, 111, s(491), s(911), Channel::Red, row == Some(true));
        stamp(165, 111, s(491), s(911), Channel::Red, row == Some(false));
        for y in s(15)..s(73) {
            for x in tab + s(16)..tab + s(142) {
                buf[4 * (y * width + x) + 2] = 140;
            }
        }
    }
    #[test]
    fn cache_rechecks_moved_or_occluded_controls_and_never_needs_create() {
        for (w, h) in [
            (2560, 1440),
            (2560, 1351),
            (1920, 1080),
            (3440, 1440),
            (1280, 720),
        ] {
            let mut buf = vec![0; w * h * 4];
            let read = |data: &[u8]| ClassFrame::new(data, w, h).unwrap().character_selection();
            for shift in [0, 13] {
                buf.fill(0);
                draw(&mut buf, w, shift, true, None);
                assert!(read(&buf), "{w}x{h} shift {shift}");
                assert!(read(&buf));
                buf[..4 * w * (h / 5)].fill(0);
                assert!(!read(&buf));
            }
            buf.fill(0);
            draw(&mut buf, w, 0, false, None);
            assert!(!read(&buf));
        }
    }
    #[test]
    fn white_focus_can_be_on_an_unselected_row() {
        let mut buf = vec![0; 2560 * 1440 * 4];
        for selected in [true, false, true] {
            draw(&mut buf, 2560, 0, false, Some(selected));
            for y in 911..1022 {
                for x in 491..656 {
                    if y < 915 || y >= 1018 || x >= 651 {
                        let i = (y * 2560 + x) * 4;
                        buf[i..i + 3].fill(235);
                    }
                }
            }
            assert_eq!(
                ClassFrame::new(&buf, 2560, 1440)
                    .unwrap()
                    .character_selection(),
                selected
            );
        }
    }
    #[test]
    fn filtered_tab_and_row_still_require_both_trims_and_the_selected_texture() {
        let (w, h) = (1280, 720);
        let read = |data: &[u8]| ClassFrame::new(data, w, h).unwrap().character_selection();
        for selected in [true, false, true] {
            let mut frame = vec![0; w * h * 4];
            draw(&mut frame, w, 5, false, Some(selected));
            let mut filtered = frame.clone();
            // Half-pixel shift on both axes, with no divider to hide a row error.
            for i in 4 * (w + 1)..frame.len() {
                filtered[i] = ((frame[i] as u16
                    + frame[i - 4] as u16
                    + frame[i - 4 * w] as u16
                    + frame[i - 4 * w - 4] as u16)
                    / 4) as u8;
            }
            assert_eq!(read(&filtered), selected);
            if selected {
                for (x, y, width, height) in [(605, 4, 15, 40), (1184, 580, 65, 75)] {
                    let mut missing = filtered.clone();
                    for row in y..y + height {
                        let start = 4 * (row * w + x);
                        missing[start..start + 4 * width].fill(0);
                    }
                    assert!(!read(&missing), "missing right trim at {x},{y}");
                    assert!(read(&filtered));
                }
            }
        }
    }

    #[test]
    fn resampled_rows_keep_hover_separate_without_the_divider() {
        for selected in [true, false] {
            let mut src = image::RgbaImage::new(2560, 1440);
            draw(&mut src, 2560, 0, false, Some(selected));
            for (w, h) in [(1152, 648), (1440, 810), (2048, 1152)] {
                let im = image::imageops::resize(&src, w, h, image::imageops::FilterType::Triangle);
                assert_eq!(
                    ClassFrame::new(&im, w as usize, h as usize)
                        .unwrap()
                        .character_selection(),
                    selected,
                    "{w}x{h}"
                );
            }
        }
    }
}
