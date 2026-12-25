//! Visible controls over the scrolling tree. These are UI bounds, not the
//! engine's scissor or hit-test rectangles. Coordinates are half-open.
use crate::{
    icon_rim::RimFrame,
    matcher::{RectI, ViewKind},
};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Drawer {
    pub panel: RectI,
    pub arrow: RectI,
    pub legend: RectI,
    pub header_seen: bool,
    pub legend_seen: bool,
}

fn px(height: usize, units: f32) -> i32 {
    (units * height as f32 / 1200.).round() as i32
}

pub(crate) fn fullscreen_clip(w: usize, h: usize) -> RectI {
    // SkillTree (546515) Top_BG and bottom-anchored Legend (162972).
    let y = px(h, 85.);
    RectI {
        x: 0,
        y,
        w: w as i32,
        h: px(h, 1133.) - y,
    }
}

fn rect(x: i32, y: i32, right: i32, bottom: i32) -> RectI {
    RectI {
        x,
        y,
        w: right - x,
        h: bottom - y,
    }
}

impl Drawer {
    // Six 76-unit slots with five gaps of 10 and 40 units at either end.
    // The 270-unit container has nBottom=-115 when folded. Its arrow is
    // a separate 59 x 60 control with nTop=-21, not a full-width strip.
    fn new(w: usize, h: usize, top: i32, edge: i32, header_seen: bool, legend_seen: bool) -> Self {
        let x = |dx: f32| (w as f32 * 0.5 + dx * h as f32 / 1200.).round() as i32;
        let y = top - px(h, 21.);
        Self {
            panel: rect(x(-293.), top, x(293.), edge),
            arrow: rect(x(-29.5), y, x(29.5), y + px(h, 60.)),
            legend: rect(0, edge, w as i32, h as i32),
            header_seen,
            legend_seen,
        }
    }
    fn unknown(w: usize, h: usize) -> Self {
        Self::new(w, h, px(h, 910.), px(h, 1133.), false, false)
    }
}

pub(crate) fn controls(
    w: usize,
    h: usize,
    view: ViewKind,
    drawer: Option<Drawer>,
) -> impl Iterator<Item = RectI> {
    let p = |u| px(h, u);
    let right = w as i32;
    let mut masks = [RectI::default(); 5];
    match view {
        ViewKind::Fullscreen => {
            let d = drawer.unwrap_or_else(|| Drawer::unknown(w, h));
            masks = [
                rect(p(70.), p(105.), p(380.), p(265.)),
                rect(right - p(425.), p(105.), right - p(25.), p(165.)),
                d.panel,
                d.arrow,
                d.legend,
            ];
        }
        ViewKind::Panel => {
            // Side panel: keep the existing visual clearance anchored at right.
            masks[0] = rect(right - p(755.), p(150.), right - p(467.), p(265.));
        }
        ViewKind::None => {}
    }
    masks.into_iter().filter(|r| r.w > 0 && r.h > 0)
}

pub(crate) fn intersects(r: RectI, x: f32, y: f32, rx: f32, ry: f32) -> bool {
    let overlaps = |at: f32, radius: f32, low: i32, extent: i32| {
        at - radius < (low + extent) as f32
            && if radius == 0. {
                at >= low as f32
            } else {
                at + radius > low as f32
            }
    };
    overlaps(x, rx, r.x, r.w) && overlaps(y, ry, r.y, r.h)
}

static ART: LazyLock<[image::GrayAlphaImage; 2]> = LazyLock::new(|| {
    let mut data = include_bytes!("../../../../data/scene-skill-controls.pack").as_slice();
    std::array::from_fn(|_| {
        let size = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        let (png, rest) = data[4..].split_at(size);
        data = rest;
        image::load_from_memory(png)
            .expect("native skill control")
            .into_luma_alpha8()
    })
});

#[derive(Default)]
struct Samples {
    n: f64,
    a: f64,
    b: f64,
    aa: f64,
    bb: f64,
    ab: f64,
}
impl Samples {
    fn add(&mut self, a: f64, b: f64) {
        self.n += 1.;
        self.a += a;
        self.b += b;
        self.aa += a * a;
        self.bb += b * b;
        self.ab += a * b;
    }
    fn score(&self) -> f64 {
        let norm = (self.n * self.aa - self.a * self.a) * (self.n * self.bb - self.b * self.b);
        if norm > 0. {
            (self.n * self.ab - self.a * self.b) / norm.sqrt()
        } else {
            0.
        }
    }
}
fn gray(f: &RimFrame<'_>, x: i32, y: i32) -> f64 {
    let i = (y as usize * f.width + x as usize) * 4;
    let b = &f.pixels[i..];
    (29. * b[0] as f64 + 150. * b[1] as f64 + 77. * b[2] as f64) / 256.
}

struct Templates {
    height: usize,
    edge: Vec<f64>,
    heading: Vec<(i32, i32, f64)>,
}
impl Templates {
    fn new(height: usize) -> Self {
        let p = |u| px(height, u);
        let w = p(536.);
        let h = p(70.);
        let mut heading = Vec::new();
        // Sample the left ornament only. Neither translated text nor assigned
        // skills contribute to a title match. Resample the artwork, never the frame.
        let src = &ART[0];
        for y in (0..h * 7 / 8).step_by(2) {
            for x in (w / 10..w * 7 / 20).step_by(6) {
                let sx = (x as f32 + 0.5) * src.width() as f32 / w as f32 - 0.5;
                let sy = ((y as f32 + 0.5) * src.height() as f32 / h as f32 - 0.5).max(0.);
                let [l, a] = image::imageops::interpolate_bilinear(src, sx, sy)
                    .unwrap()
                    .0;
                if a > 220 {
                    heading.push((x - w / 2, y, l as f64));
                }
            }
        }
        let src = &ART[1];
        let row = |y: u32| {
            (30..src.width() - 30)
                .map(|x| src.get_pixel(x, y).0[0] as f64)
                .sum::<f64>()
                / (src.width() - 60) as f64
        };
        // Legend tile 2435722004, flImageScale=.5, first 10 layout units.
        let edge = (0..p(10.))
            .map(|y| {
                let t = ((y as f64 + 0.5) * src.height() as f64 / p(65.) as f64 - 0.5).max(0.);
                row(t as u32) * (1. - t.fract()) + row(t as u32 + 1) * t.fract()
            })
            .collect();
        Self {
            height,
            edge,
            heading,
        }
    }
    fn legend(&self, f: &RimFrame<'_>) -> Option<i32> {
        let (w, h) = (f.width as i32, self.height);
        // Both sides must peak at the same edge. Reject distinct competing
        // edges, not a genuine displacement from the native layout estimate.
        let mut peak = None;
        let mut first = None;
        for y in px(h, 1113.)..=px(h, 1153.) {
            let mut score = 1f64;
            for sign in [-1, 1] {
                let mut s = Samples::default();
                for (dy, &t) in self.edge.iter().enumerate() {
                    for k in 0..16 {
                        let x = w / 2 + sign * (w * 3 / 10 - px(h, (k * 5) as f32));
                        s.add(gray(f, x, y + dy as i32), t);
                    }
                }
                score = score.min(s.score());
                if score < 0.75 {
                    break;
                }
            }
            if score >= 0.75 {
                if y - *first.get_or_insert(y) > 1 {
                    return None;
                }
                if peak.is_none_or(|(_, best)| score > best) {
                    peak = Some((y, score));
                }
            }
        }
        peak.map(|(y, _)| y)
    }
    fn header(&self, f: &RimFrame<'_>) -> Option<i32> {
        let h = self.height;
        let cx = f.width as i32 / 2;
        let check = |y: i32| {
            let mut red = 0;
            let mut white = 0;
            for dy in (-12..=12).step_by(3) {
                for dx in (-12..=12).step_by(3) {
                    let i = ((y - px(h, 16.) + px(h, dy as f32)) as usize * f.width
                        + (cx + px(h, dx as f32)) as usize)
                        * 4;
                    let b = &f.pixels[i..];
                    red += i32::from(b[2] > 65 && b[2].saturating_sub(b[0].max(b[1])) > 40);
                    white += i32::from(b[1] >= 130 && b[0] >= 100 && b[2] >= 120);
                }
            }
            red >= 16 && white >= 5
        };
        let score = |y: i32| {
            let mut best = 0f64;
            for dx in -1..=1 {
                let mut s = Samples::default();
                for &(x, dy, t) in &self.heading {
                    s.add(gray(f, cx + x + dx, y + dy), t);
                }
                best = best.max(s.score());
            }
            best
        };
        // First check both resting positions. During travel, follow a measured
        // header only when the button also moves with it.
        let low = px(h, 935.);
        let high = px(h, 1070.);
        let mut best = 0.60;
        let mut pos = None;
        for range in [high - 2..=high + 2, low - 2..=low + 2, low + 3..=high - 3] {
            for y in range {
                if !check(y) {
                    continue;
                }
                let value = score(y);
                if value > best {
                    best = value;
                    pos = Some(y);
                }
            }
            if pos.is_some() {
                break;
            }
        }
        pos
    }
}

pub(crate) fn bounds(frame: &RimFrame<'_>, view: ViewKind) -> Option<Drawer> {
    use std::cell::RefCell;
    thread_local! {static CACHE:RefCell<Option<Templates>>=const {RefCell::new(None)};}
    let (w, h) = (frame.width, frame.height);
    if view != ViewKind::Fullscreen
        || !(540..=16384).contains(&h)
        || w < h
        || w > 16384
        || frame.pixels.len() != w * h * 4
    {
        return None;
    }
    CACHE.with_borrow_mut(|cache| {
        if cache.as_ref().is_none_or(|t| t.height != h) {
            *cache = Some(Templates::new(h));
        }
        let t = cache.as_ref()?;
        let edge = t.legend(frame);
        let heading = t.header(frame);
        // If the title is obscured reserve the expanded range. Never infer
        // clearance below the native Legend from one missing or moving edge.
        let top = heading.map_or(px(h, 910.), |y| y - px(h, 25.));
        Some(Drawer::new(
            w,
            h,
            top,
            edge.unwrap_or(px(h, 1133.)),
            heading.is_some(),
            edge.is_some(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn half_open_controls_leave_clear_space_beside_arrow() {
        let d = Drawer::new(2560, 1440, 1254, 1360, true, true);
        assert_eq!((d.panel.x, d.panel.y, d.legend.y), (928, 1254, 1360));
        assert_eq!(d.arrow.y, 1229);
        assert!(!intersects(d.panel, 923., 1260., 5., 5.));
        assert!(intersects(d.panel, 924., 1260., 5., 5.));
        assert!(intersects(d.arrow, 1280., 1230., 4., 4.));
        assert!(!intersects(d.arrow, 1180., 1230., 4., 4.));
        assert!(intersects(d.panel, 928., 1254., 0., 0.));
        assert!(!intersects(d.panel, 1632., 1254., 0., 0.));
        let unknown = Drawer::unknown(2560, 1440);
        assert_eq!(unknown.panel.y, 1092);
        assert!(intersects(unknown.panel, 1030., 1110., 0., 0.));
        assert!(!intersects(d.panel, 1030., 1110., 0., 0.));
        let c = fullscreen_clip(2560, 1440);
        assert_eq!(c.y + c.h, d.legend.y);
    }
}
