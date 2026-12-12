//! Skill captions share the same projected coordinates as the icon rims.
//! Only text that fits in one line and leaves room for the game is shown.
use super::*;
use crate::matcher::RectI;
use windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP;
use windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_NO_WRAP;

pub(super) struct Captions {
    clip: RectI,
    occupied: Vec<RectI>,
    min_radius: f32,
}

fn overlaps(r: RectI, s: RectI) -> bool {
    r.x < s.x + s.w && r.x + r.w > s.x && r.y < s.y + s.h && r.y + r.h > s.y
}

impl Captions {
    pub(super) fn new(
        build: &BuildData,
        index: usize,
        m: &MatchResult,
        target: WindowTarget,
    ) -> Self {
        let clip = m.clip_rect.unwrap_or(RectI {
            x: 0,
            y: 0,
            w: target.width as i32,
            h: target.height as i32,
        });
        let nodes = &build.variants[index].nodes;
        let mut occupied = Vec::with_capacity(nodes.len() + build.hubs.len() + 8);
        let mut protect = |x, y, radius: f32, extra: i32| {
            let (x, y) = m.canvas_to_screen(x, y);
            let r = radius.ceil() as i32 + 5;
            let bounds = RectI {
                x: x.round() as i32 - r,
                y: y.round() as i32 - r,
                w: r * 2,
                h: r * 2 + extra,
            };
            if overlaps(bounds, clip) {
                occupied.push(bounds);
            }
        };
        // Reserve even unconfirmed branch positions. Weak or occluded rims
        // must never become a good place to put a caption.
        for node in nodes {
            let shape = RimShape::for_node(node);
            let radius = shape.nominal_rim(0., 0., m.scale).rx;
            protect(
                node.x,
                node.y,
                radius,
                if shape == RimShape::Square { 23 } else { 0 },
            );
        }
        for hub in &build.hubs {
            protect(hub.x, hub.y, 92. * m.scale, 0);
        }
        Self {
            clip,
            occupied,
            min_radius: RimShape::Square.nominal_rim(0., 0., m.scale).ry + 2.,
        }
    }

    fn place(&mut self, rim: IconRim, w: i32, h: i32) -> Option<RectI> {
        let c = self.clip;
        let cx = rim.x.round() as i32;
        let gap = 8;
        // An unlearned skill's inner frame can be smaller than the
        // projected square that was reserved before measuring the rim.
        let ry = rim.ry.max(self.min_radius);
        // Keep the label over the icon, even when shifting it to clear a
        // neighbouring branch. Leave space below for the game's own rank.
        let left = (cx - w + 8).max(c.x + 2);
        let right = (cx - 8).min(c.x + c.w - w - 2);
        if left > right {
            return None;
        }
        for y in [
            (rim.y - ry).floor() as i32 - h - gap,
            (rim.y + ry).ceil() as i32 + 23 + gap,
        ] {
            if y < c.y + 2 || y + h > c.y + c.h - 2 {
                continue;
            }
            let center = (cx - w / 2).clamp(left, right);
            let candidates = std::iter::once(center).chain(
                self.occupied
                    .iter()
                    .filter(|r| r.y < y + h && y < r.y + r.h)
                    .flat_map(|r| [r.x - w, r.x + r.w])
                    .filter(|x| (left..=right).contains(x)),
            );
            let best = candidates
                .map(|x| RectI { x, y, w, h })
                .filter(|r| !self.occupied.iter().any(|s| overlaps(*r, *s)))
                .min_by_key(|r| (r.x - center).abs());
            if let Some(r) = best {
                self.occupied.push(RectI {
                    x: r.x - 3,
                    y: r.y - 3,
                    w: w + 6,
                    h: h + 6,
                });
                return Some(r);
            }
        }
        None
    }

    unsafe fn layout(
        &mut self,
        layer: &Direct2DOverlay,
        rim: IconRim,
        label: &str,
    ) -> Option<(IDWriteTextLayout, RectI)> {
        if label.len() > 512 || label.chars().any(char::is_control) {
            return None;
        }
        let wide: Vec<_> = label.encode_utf16().collect();
        let layout = layer
            .dwrite_factory
            .CreateTextLayout(
                &wide,
                layer.cached_skill_font.as_ref()?,
                self.clip.w as f32,
                128.,
            )
            .ok()?;
        layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics).ok()?;
        if metrics.lineCount != 1 || metrics.width <= 0. || metrics.height <= 0. {
            return None;
        }
        let w = metrics.width.ceil() as i32 + 14;
        let h = metrics.height.ceil() as i32 + 2;
        layout.SetMaxWidth(w as f32).ok()?;
        layout.SetMaxHeight(h as f32).ok()?;
        Some((layout, self.place(rim, w, h)?))
    }

    pub(super) unsafe fn draw(&mut self, layer: &Direct2DOverlay, rim: IconRim, label: &str) {
        let Some((layout, r)) = self.layout(layer, rim, label) else {
            return;
        };
        let pill = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: r.x as f32,
                top: r.y as f32,
                right: (r.x + r.w) as f32,
                bottom: (r.y + r.h) as f32,
            },
            radiusX: 3.,
            radiusY: 3.,
        };
        layer
            .d2d_rt
            .FillRoundedRectangle(&pill, &layer.brushes.badge_bg);
        layer
            .d2d_rt
            .DrawRoundedRectangle(&pill, &layer.brushes.gold_ring, 1., None);
        layer.d2d_rt.DrawTextLayout(
            D2D_POINT_2F {
                x: r.x as f32,
                y: r.y as f32,
            },
            &layout,
            &layer.brushes.text_gold,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captions_never_crop_or_share_the_same_space() {
        let mut c = Captions {
            clip: RectI {
                x: 10,
                y: 50,
                w: 230,
                h: 200,
            },
            occupied: vec![],
            min_radius: 32.,
        };
        let r = RimShape::Square.nominal_rim(50., 85., 0.9);
        assert!(c.place(r, 231, 25).is_none());
        let first = c.place(r, 140, 25).unwrap();
        assert!(first.x > 10 && first.y > 140 && first.y + first.h < 250);
        assert!(c.place(r, 140, 25).is_none());
    }

    #[test]
    fn eternal_tree_single_line_keeps_the_branch_and_rank_clear() {
        let mut layer = Direct2DOverlay::layer(2560, 1440, vec![]).unwrap();
        let scale = 0.885;
        layer.ensure_skill_font(16);
        // Native WGC positions before and after dragging the Eternal tree.
        for (dx, dy) in [(0, 0), (79, -259)] {
            let rect = |x, y, w, h| RectI {
                x: x + dx,
                y: y + dy,
                w,
                h,
            };
            let forbidden = vec![
                rect(2081, 1153, 44, 44),
                rect(1745, 1100, 172, 172),
                rect(2010, 1260, 80, 26),
                rect(1910, 686, 68, 90),
                rect(2010, 1198, 62, 88),
            ];
            for (x, y, text) in [
                (1944, 720, "突刺打击 目标1/15"),
                (2039, 1231, "旋风斩 目标15/15"),
                (2039, 1231, "旋风斩 目标15 · 现19含加成"),
            ] {
                let mut c = Captions {
                    clip: RectI {
                        x: 1660,
                        y: 312,
                        w: 870,
                        h: 1034,
                    },
                    occupied: forbidden.clone(),
                    min_radius: 32.,
                };
                let rim = RimShape::Square.nominal_rim((x + dx) as f32, (y + dy) as f32, scale);
                let (layout, r) = unsafe { c.layout(&layer, rim, text).unwrap() };
                let mut m = DWRITE_TEXT_METRICS::default();
                unsafe {
                    layout.GetMetrics(&mut m).unwrap();
                }
                println!("{text} {r:?} measured {}x{}", m.width, m.height);
                assert_eq!(m.lineCount, 1);
                assert!(m.width + 13. <= r.w as f32 && m.height + 1. <= r.h as f32);
                assert!(forbidden.iter().all(|b| !overlaps(r, *b)));
                assert!(unsafe { c.layout(&layer, rim, "换行\n拒绝").is_none() });
            }
        }
    }
}
