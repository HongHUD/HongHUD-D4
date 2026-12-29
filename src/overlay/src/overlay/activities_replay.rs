//! Check the Direct2D activity layer before presentation. The reading and
//! its paint are not evidence of a player action or a confirmed scene.
use super::Direct2DOverlay;
use crate::{
    desktop_session::Selection, mercenary_panel::Mark, paragon::Frame, runtime::Display,
    ui_layout::Anchor,
};
use serde_json::{json, Value};
use std::time::Instant;

pub(crate) struct Canvas(Direct2DOverlay);

impl Canvas {
    pub(crate) fn new(frame: &Frame<'_>, selection: &Selection) -> Self {
        Self(Direct2DOverlay::replay_layer(
            frame,
            &selection.build,
            selection.variant,
        ))
    }

    pub(crate) fn inspect(
        &mut self,
        frame: &Frame<'_>,
        selection: &Selection,
        content: &Display<'_>,
    ) -> Value {
        let layer = &mut self.0;
        layer.variant_idx = selection.variant;
        let start = Instant::now();
        layer.replay_paint(&selection.build, frame, content, None);
        let draw_us = start.elapsed().as_micros();
        let pixels = layer.replay_pixels();
        let (w, h) = (frame.width as i32, frame.height as i32);
        let (s, left) = Anchor::Right.mapping(w, h);
        let ink = |x: i32, y: i32| {
            let i = ((y * w + x) * 4) as usize;
            let [b, g, r, a] = pixels[i..i + 4] else {
                unreachable!()
            };
            let color = if a < 100 || r.max(b) < 90 {
                ""
            } else if r < b / 2 {
                "blue"
            } else if b < r / 2 {
                "gold"
            } else if g.abs_diff(b) < 8 && r.abs_diff(b) < 8 {
                "white"
            } else {
                "unknown"
            };
            (a > 0, color)
        };
        let count = |[x0, y0, x1, y1]: [i32; 4], color: Option<&str>| {
            let mut n = 0;
            for y in y0.max(0)..y1.min(h) {
                for x in x0.max(0)..x1.min(w) {
                    let (has_ink, actual) = ink(x, y);
                    n += usize::from(has_ink && color.is_none_or(|c| c == actual));
                }
            }
            n
        };
        let ring = |x: f32, y: f32, r: f32, color: &str| {
            let mut arcs = [0u32; 4];
            let mut edges = [w, 0, h, 0];
            let (cx, cy) = (x.round() as i32, y.round() as i32);
            let d = r.ceil() as i32 + 3;
            for v in (cy - d).max(0)..(cy + d + 1).min(h) {
                for u in (cx - d).max(0)..(cx + d + 1).min(w) {
                    let (dx, dy) = (u as f32 + 0.5 - x, v as f32 + 0.5 - y);
                    let sq = dx * dx + dy * dy;
                    if sq >= (r - 3.).powi(2) && sq <= (r + 3.).powi(2) && ink(u, v).1 == color {
                        arcs[usize::from(dx > 0.) + 2 * usize::from(dy > 0.)] += 1;
                        edges[0] = edges[0].min(u);
                        edges[1] = edges[1].max(u + 1);
                        edges[2] = edges[2].min(v);
                        edges[3] = edges[3].max(v + 1);
                    }
                }
            }
            let center = count([cx - 3, cy - 3, cx + 3, cy + 3], None);
            json!({"xy":[x,y],"r":r,"color":color,"arcs":arcs,"center_ink":center,"ink_edges":edges})
        };
        let mut marks = Vec::new();
        if let Some(war) = content.warplan {
            for m in &war.marks {
                let color = match m.current {
                    None => "unknown",
                    Some(0) => "white",
                    Some(n) if n < m.target => "blue",
                    Some(_) => "gold",
                };
                let mut sample = ring(m.x as f32, m.y as f32, m.radius as f32, color);
                let y = m.y - m.radius;
                let px = layer.cached_font_px;
                sample["id"] = json!(m.id);
                sample["badge_ink"] = json!(count(
                    [m.x - px * 2, y - px, m.x + px * 2, y - 3],
                    Some(color)
                ));
                marks.push(sample);
            }
        }
        if let Some(merc) = content.feedback.mercenary {
            let brush = |matched| if matched { "gold" } else { "white" };
            for m in merc.marks().into_iter().flatten() {
                marks.push(match m {
                    Mark::Line { x, y, w, matched } => {
                        let (x, y) = (x as f32 * s + left, y as f32 * s);
                        let color = brush(matched);
                        let width = w as f32 * s;
                        let n = count(
                            [
                                x.floor() as _,
                                y.floor() as _,
                                (x + width).ceil() as _,
                                (y + 3. * s).ceil() as _,
                            ],
                            Some(color),
                        );
                        json!({"xy":[x,y],"width":width,"color":color,"line_ink":n})
                    }
                    Mark::Ring {
                        x,
                        y,
                        radius,
                        matched,
                    } => ring(
                        x as f32 * s + left,
                        y as f32 * s,
                        radius as f32 * s,
                        brush(matched),
                    ),
                });
            }
        }
        // Fixed bounds of the right panel exclude the separate status label.
        // Keep them independent of the returned marks, including empty plans.
        let (x0, y0) = Anchor::Right.xy(w, h, 1650, 320);
        let (_, y1) = Anchor::Right.xy(w, h, 1650, 1240);
        let panel = count([x0, y0, w, y1], None);
        let header = count([x0, (90. * s) as i32, w, (210. * s) as i32], None);
        let portraits = [356, 848].map(|y| {
            let (x, y) =
                Anchor::Right.xy(w, h, if left + 1300. * s >= 0. { 1460 } else { 1825 }, y);
            let r = (28. * s).round() as i32;
            count([x - r, y - r, x + r, y + r], None)
        });
        let tooltip = content
            .warplan
            .and_then(|view| view.tooltip)
            .map(|rect| count(rect, None));
        json!({"draw_us":draw_us,"panel_ink":panel,"header_ink":header,"portrait_ink":portraits,"tooltip_ink":tooltip,"marks":marks})
    }
}
