//! Read actual class guidance on the offscreen DIB. No source pixels are
//! modified. A matching drawing verifies paint, never the game's selection.
use super::{CharacterClass, Direct2DOverlay};
use crate::{desktop_session::Selection, paragon::Frame, runtime::Display, ui_layout::Anchor};
use serde_json::{json, Value};
use std::time::Instant;

struct Ink<'a> {
    pixels: &'a [u8],
    width: i32,
    height: i32,
}

impl Ink<'_> {
    fn badge_ink(&self, name: &str) -> [usize; 2] {
        let anchor = Anchor::Right;
        crate::expertise::mechanics::badge_layout(self.width, self.height, 0, name).map(|r| {
            let (left, top) = anchor.xy(self.width, self.height, r.x, r.y);
            let (right, bottom) = anchor.xy(self.width, self.height, r.x + r.w, r.y + r.h);
            (top.max(0)..bottom.min(self.height))
                .map(|y| {
                    (left.max(0)..right.min(self.width))
                        .filter(|&x| self.pixel(x, y)[3] != 0)
                        .count()
                })
                .sum()
        })
    }

    fn pixel(&self, x: i32, y: i32) -> [u8; 4] {
        let at = ((y * self.width + x) as usize) * 4;
        self.pixels[at..at + 4].try_into().unwrap()
    }

    fn line(&self, (x, y, w): (i32, i32, i32), selected: bool) -> Value {
        let project = |x, y| Anchor::Right.xy(self.width, self.height, x, y);
        let (left, top) = project(x, y);
        let (right, bottom) = project(x + w, y + 3);
        let (mut x0, mut y0, mut x1, mut y1) = (self.width, self.height, -1, -1);
        let (mut gold, mut white) = (0, 0);
        for v in (top - 2).max(0)..(bottom + 2).min(self.height) {
            for u in (left - 2).max(0)..(right + 2).min(self.width) {
                let [b, g, r, a] = self.pixel(u, v);
                if a < 128 {
                    continue;
                }
                x0 = x0.min(u);
                x1 = x1.max(u);
                y0 = y0.min(v);
                y1 = y1.max(v);
                gold += usize::from(r > g && g > b && b < r / 2);
                white += usize::from(r == g && g == b);
            }
        }
        let ink = (x0 <= x1).then_some([x0, y0, x1 - x0 + 1, y1 - y0 + 1]);
        if left >= 0 && top >= 0 && right <= self.width && bottom <= self.height {
            assert!(
                if selected { gold > 0 } else { white > 0 },
                "class line missing or wrong color"
            );
        }
        json!({"projected":[left,top,right-left,bottom-top], "ink":ink, "gold":gold, "white":white})
    }

    fn enchant_corners(&self, anchor: Anchor, r: crate::matcher::RectI) -> [bool; 4] {
        let (left, top) = anchor.xy(self.width, self.height, r.x, r.y);
        let (right, bottom) = anchor.xy(self.width, self.height, r.x + r.w, r.y + r.h);
        let margin = ((right - left).min(bottom - top) / 4).max(1);
        [(left, top), (right, top), (left, bottom), (right, bottom)].map(|(x, y)| {
            ((y - margin).max(0)..(y + margin).min(self.height)).any(|v| {
                ((x - margin).max(0)..(x + margin).min(self.width)).any(|u| {
                    let [b, g, r, _] = self.pixel(u, v);
                    r > 140 && g > 100 && b < r / 2
                })
            })
        })
    }
}

impl Direct2DOverlay {
    pub(crate) fn inspect_class_paint(
        surface: &mut Option<Self>,
        selection: &Selection,
        frame: &Frame<'_>,
        display: &Display<'_>,
        class: Option<CharacterClass>,
    ) -> Value {
        let build = &selection.build;
        let (width, height) = (frame.width as i32, frame.height as i32);
        let layer = surface.get_or_insert_with(|| {
            Self::layer(
                width,
                height,
                build.variants.iter().map(|v| v.name.clone()).collect(),
            )
            .unwrap()
        });
        layer.variant_idx = selection.variant;
        let start = Instant::now();
        layer.replay_paint(build, frame, display, class);
        let render_us = start.elapsed().as_micros();
        let ink = Ink {
            pixels: layer.replay_pixels(),
            width,
            height,
        };
        let feedback = display.feedback;
        let badge_ink = display.expertise.map(|view| {
            let plan = &display.plans.unwrap().mechanics;
            let counts = ink.badge_ink(&plan.goals[0].name);
            if view.badge_visible {
                assert!(
                    counts[1] != 0 && (plan.goals[0].art.is_none() || counts[0] != 0),
                    "missing unobstructed weapon badge"
                );
            } else {
                assert_eq!(counts, [0, 0], "weapon badge drew over protected text");
            }
            counts
        });
        let weapon = display
            .expertise
            .map(|view| ink.line(view.line(), view.matched()));
        let shard = feedback
            .shards
            .map(|view| ink.line(view.line(), view.matched()));
        let fragment = feedback
            .shards
            .and_then(|view| view.fragment_line())
            .map(|(x, y, w, matched)| ink.line((x, y, w), matched));
        let marks = feedback.mechanic_marks.marks.map(|mark| {
            let m = mark?;
            if let Some(centered) = feedback.enchant_slots {
                let anchor = if centered {
                    Anchor::Center
                } else {
                    Anchor::Right
                };
                let corners = ink.enchant_corners(anchor, m.rect);
                assert!(m.matched() && corners.iter().all(|&corner| corner));
                Some(json!({"gold_corners":corners}))
            } else {
                let r = m.rect;
                Some(ink.line((r.x, r.y + r.h + 4, r.w), m.matched()))
            }
        });
        // Only the normal top-left status line can remain after a revocation.
        // Reusing the same surface exercises clearing even on an empty page.
        let body_ink = ink.pixels[64 * frame.width * 4..]
            .chunks_exact(4)
            .filter(|pixel| pixel[3] != 0)
            .count();
        if weapon.is_none()
            && shard.is_none()
            && feedback.mechanic.is_none()
            && marks.iter().all(Option::is_none)
        {
            assert_eq!(body_ink, 0, "class guidance survived loss of evidence");
        }
        json!({"weapon":weapon, "badge_ink":badge_ink, "shard":shard, "fragment":fragment,
            "marks":marks, "body_ink":body_ink, "render_us":render_us})
    }
}
