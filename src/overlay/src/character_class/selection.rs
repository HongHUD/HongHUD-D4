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
            Self::Divider => (p[0] as i32 - 2 * p[2] as i32 / 5 - 20).max(0),
        }
    }
}

struct Patch {
    w: usize,
    h: usize,
    channel: Channel,
    samples: Vec<(usize, i32)>,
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
        // Stratify both axes including the seam at the outer edge. An inner
        // mask removes focus strokes and the reorder button on hovered rows.
        let (cols, rows) = (w.min(24), h.min(24));
        let coord = |i: usize, n: usize, len: usize, src: usize| {
            let p = i * (len - 1) / (n - 1).max(1);
            let u = ((p as f32 + 0.5) * src as f32 / len as f32 - 0.5).max(0.);
            (p, u as usize, u.fract())
        };
        for j in 0..rows {
            let (y, v, fy) = coord(j, rows, h, sh);
            for i in 0..cols {
                let (x, u, fx) = coord(i, cols, w, sw);
                if mask && (v < 9 || v >= sh - 9 || u >= sw * 2 / 3) {
                    continue;
                }
                let lerp = |a: f32, b: f32, f: f32| a + f * (b - a);
                let row = |r: usize| {
                    lerp(
                        raw[r * sw + u] as f32,
                        raw[r * sw + (u + 1).min(sw - 1)] as f32,
                        fx,
                    )
                };
                let mut value = lerp(row(v), row((v + 1).min(sh - 1)), fy);
                if fade {
                    value *= 1. - 0.6 * (v as f32 + 0.5) / sh as f32;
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
        Self {
            w,
            h,
            channel,
            samples,
        }
    }
    fn score(&self, f: ClassFrame, (x, y): Point) -> f32 {
        if x + self.w > f.width || y + self.h > f.height {
            return 0.;
        }
        let p = &f.pixels[4 * (y * f.width + x)..];
        let (mut a, mut b, mut aa, mut bb, mut ab) = (0, 0, 0, 0, 0);
        let correlation = |n: i32, a: i32, b: i32, aa: i32, bb: i32, ab: i32| {
            let var = |sum: i32, sq: i32| sq as f32 - (sum as f32) * (sum as f32) / n as f32;
            let (va, vb) = (var(a, aa), var(b, bb));
            if va < 25. * n as f32 || vb <= 0. {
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

struct Detector {
    size: Point,
    tab: [Patch; 2],
    play: [Patch; 2],
    divider: [Patch; 2],
    row: Patch,
    faded: Patch,
    inner: Patch,
    hover: Patch,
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
        Self {
            size: (f.width, f.height),
            tab,
            play,
            divider,
            row: row(selected, false, false),
            faded: row(selected, false, true),
            inner: row(selected, true, false),
            hover: row(other, true, false),
            last: [None; 4],
        }
    }

    fn detects(&mut self, f: ClassFrame) -> bool {
        let w = f.width;
        let h = f.height;
        let s = |v| f.px(v);
        let [tab, play, divider, row] = &mut self.last;
        let pair = |p: Point, parts: &[Patch; 2], distance, slack| {
            let left = parts[0].score(f, p);
            if left < 0.72 {
                return false;
            }
            let x = p.0 + s(distance);
            let dx = s(slack);
            (x.saturating_sub(dx)..=x + dx).any(|u| {
                (p.1.saturating_sub(1)..=p.1 + 1).any(|y| left + parts[1].score(f, (u, y)) >= 1.68)
            })
        };
        // 1 AND 2 AND (3 OR 4). The account can be out of empty slots.
        if !find(
            tab,
            (w / 2 - s(470), 0),
            (w / 2 + s(30), s(96)),
            |(x, y)| {
                f.red(x + s(17), y + s(29))
                    && !f.red(x, y + s(29))
                    && pair((x, y), &self.tab, 148, 8)
            },
        ) || !find(
            play,
            (w - s(710), h - s(385)),
            (w - s(465), h - s(130)),
            |(x, y)| {
                f.red(x + s(50), y + s(36))
                    && f.red(x + s(405), y + s(36))
                    && pair((x, y), &self.play, 368, 6)
            },
        ) {
            return false;
        }

        let ornament = |(x, y)| {
            // Both horizontal arms must stand out against the character model.
            let bright = |dx| {
                let at = |dy| Channel::Divider.read(&f.pixels[4 * ((y + s(dy)) * w + x + s(dx))..]);
                at(5).max(at(4)) > 8
            };
            bright(5)
                && bright(51)
                && self
                    .divider
                    .iter()
                    .any(|part| part.score(f, (x, y)) >= 0.84)
        };
        let selected_row = |(x, y)| {
            // White focus can belong to any row, with either input device.
            // Ignore the outline and compare the interior to hover artwork
            // when the complete or bottom-shaded row cannot be verified.
            let p = (x, y);
            f.red(x + s(60), y + s(53))
                && (self.row.score(f, p) >= 0.87 || self.faded.score(f, p) >= 0.87 || {
                    let selected = self.inner.score(f, p);
                    selected >= 0.86 && selected > self.hover.score(f, p) + 0.04
                })
        };
        // Check BOTH cached alternatives before launching either search.
        if divider.is_some_and(ornament) || row.is_some_and(selected_row) {
            return true;
        }
        *divider = None;
        *row = None;
        find(
            divider,
            (w / 2 - s(170), h - s(492)),
            (w / 2 + s(113), h - s(190)),
            ornament,
        ) || find(row, (s(390), s(660)), (s(575), h - s(220)), selected_row)
    }
}
fn find(last: &mut Option<Point>, from: Point, to: Point, test: impl Fn(Point) -> bool) -> bool {
    if last.is_some_and(&test) {
        return true;
    }
    *last = (from.1..=to.1).find_map(|y| (from.0..=to.0).find(|&x| test((x, y))).map(|x| (x, y)));
    last.is_some()
}
impl ClassFrame<'_> {
    fn px(self, n: usize) -> usize {
        (self.height * n + 720) / 1440
    }
    fn red(self, x: usize, y: usize) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let p = &self.pixels[4 * (y * self.width + x)..];
        p[2] >= 62 && p[2].saturating_sub(p[1].max(p[0])) >= 32
    }
    pub(crate) fn character_selection(self) -> bool {
        // A cheap rejection pass keeps texture search off the normal gameplay path.
        let (w, h) = (self.width, self.height);
        if w < h {
            return false;
        }
        let step = self.px(12).max(1);
        let has_red = |x0, x1, y0, y1| {
            (y0..y1).step_by(step).any(|y| {
                (x0..x1)
                    .step_by(step)
                    .any(|x| self.red(x, y) && self.red(x + step, y))
            })
        };
        if !has_red(w / 2 - self.px(450), w / 2 + self.px(180), 0, self.px(150))
            || !has_red(
                w - self.px(650),
                w - self.px(100),
                h - self.px(365),
                h - self.px(100),
            )
        {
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
}
