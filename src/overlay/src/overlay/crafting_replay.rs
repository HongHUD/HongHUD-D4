//! Inspect the actual crafting underlines in the unsubmitted Direct2D layer.
//! Body ink is measured separately from the corner status text.
use super::{BuildData, CharacterClass, Direct2DOverlay};
use crate::{artisan::Ink, paragon::Frame, runtime::Display, ui_layout::Anchor};
use serde_json::{json, Value};
use std::time::Instant;

impl Direct2DOverlay {
    pub(crate) fn inspect_craft_paint(
        &mut self,
        build: &BuildData,
        frame: &Frame<'_>,
        display: &Display<'_>,
        class: Option<CharacterClass>,
    ) -> Value {
        let started = Instant::now();
        self.replay_paint(build, frame, display, class);
        let draw_us = started.elapsed().as_micros();
        let pixels = self.replay_pixels();
        let (w, h) = (frame.width as i32, frame.height as i32);
        let mut expected = Vec::new();
        if let Some(view) = display.feedback.artisan {
            for mark in view.marks.into_iter().flatten() {
                let r = mark.rect;
                let top = r.y + r.h + 1;
                let color = match mark.ink {
                    Ink::Pending => "white",
                    Ink::Met | Ink::Core => "gold",
                    Ink::Ordinary => "cyan",
                };
                expected.push(([r.x, top, r.x + r.w, top + (h + 479) / 480], color));
            }
        } else if let Some(view) = display.feedback.temper {
            let (scale, _) = Anchor::Left.mapping(w, h);
            for (x, y, width) in view.lines() {
                let low = |n: i32| (n as f32 * scale).floor() as i32;
                let high = |n: i32| (n as f32 * scale).ceil() as i32;
                expected.push(([low(x), low(y), high(x + width), high(y + 3)], "white"));
            }
        }

        let mut counts = vec![0_usize; expected.len()];
        let mut extra = 0_usize;
        // CraftingContainer is a 780-unit panel in the 1200-unit UI.
        let right = ((780 * h + 1199) / 1200).min(w);
        for y in h * 70 / 1200..h {
            let offset = (y * w * 4) as usize;
            for (x, p) in pixels[offset..offset + right as usize * 4]
                .chunks_exact(4)
                .enumerate()
            {
                let [b, g, r, a] = p else { unreachable!() };
                if *a == 0 {
                    continue;
                }
                let x = x as i32;
                let Some(i) = expected.iter().position(|&([x0, y0, x1, y1], _)| {
                    (x0..x1).contains(&x) && (y0..y1).contains(&y)
                }) else {
                    extra += 1;
                    continue;
                };
                if *a < 100 {
                    continue;
                } // Exclude antialiased edges.
                let ink = if r.abs_diff(*g) < 8 && b.abs_diff(*g) < 8 {
                    "white"
                } else if *b > *g && *g > *r && *r < 20 {
                    "cyan"
                } else if *r > *g && *g > *b && *b < *r / 2 {
                    "gold"
                } else {
                    "unknown"
                };
                assert_eq!(ink, expected[i].1, "incorrect crafting stroke color");
                counts[i] += 1;
            }
        }
        let strokes = expected.iter().zip(counts);
        let strokes = strokes
            .map(|(&([x0, y0, x1, y1], color), n)| {
                assert!(
                    x1 > x0 && n >= (x1 - x0 - 2).max(1) as usize,
                    "missing crafting stroke"
                );
                json!({"xywh":[x0,y0,x1-x0,y1-y0],"color":color,"pixels":n})
            })
            .collect::<Vec<_>>();
        json!({"strokes":strokes,"extra_pixels":extra,"draw_us":draw_us})
    }
}
