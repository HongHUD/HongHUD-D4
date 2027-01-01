//! Check the measured body of an unassigned single tooltip. When there is
//! no focus rectangle, inspect the strips beside it in the same readback.
use crate::{affix_card::BodyEdges, matcher::RectI, paragon::Frame};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Match {
    pub bounds: [i32; 4],
    pub score: f32,
}

pub(super) fn light(frame: &Frame<'_>, x: i32, y: i32) -> i32 {
    let i = (y as usize * frame.width + x as usize) * 4;
    let p = &frame.pixels[i..i + 3];
    (p[0] as i32 + 2 * p[1] as i32 + p[2] as i32) / 4
}

// Require a coherent step across a rim, independent of its hue.
fn edge(mut delta: impl FnMut(i32) -> i32) -> bool {
    let mut misses = 0;
    for i in 0..16 {
        misses += i32::from(delta(i) < 32);
        if misses > 4 {
            return false;
        }
    }
    true
}

// Compare the central detail of the tooltip icon and slot. Use normalized
// luminance correlation so that the item tint and backdrop may vary. Scale
// the sampling grid, never the source image. Both grids stay inside the art.
fn similarity(frame: &Frame<'_>, (cx, cy): (i32, i32), [x, y, w, h]: [i32; 4]) -> f32 {
    const N: usize = 12 * 18;
    let mut template = [0f32; N];
    let mut mean = 0.;
    let px = |n: i32| (n * frame.height as i32 + 600) / 1200;
    for (i, t) in template.iter_mut().enumerate() {
        let u = cx + px(5 * (i as i32 % 12)) - px(28);
        let v = cy + px(5 * (i as i32 / 12)) - px(43);
        *t = light(frame, u, v) as f32;
        mean += *t;
    }
    let mut energy = 0.;
    for t in &mut template {
        *t -= mean / N as f32;
        energy += *t * *t;
    }
    if energy < N as f32 * 16. * 16. {
        return 0.;
    }
    let mut peak = 0f32;
    // The tile includes margins and a frame. Its visible height is close to
    // the icon height, but the inset and centering vary with the container.
    let step = (h / 36).max(2);
    for percent in [94, 100, 106, 112] {
        let offset = |i: i32| (i * 5 * h * percent + 157 * 100) / (2 * 157 * 100);
        let xs: [i32; 12] =
            std::array::from_fn(|i| x + w / 2 + offset(2 * i as i32 + 1) - offset(12));
        let ys: [i32; 18] =
            std::array::from_fn(|i| y + h / 2 + offset(2 * i as i32 + 1) - offset(18));
        let correlation = |dx: i32, dy: i32| {
            let (mut sum, mut sq, mut dot) = (0., 0., 0.);
            for (row, v) in ys.iter().enumerate() {
                for (col, u) in xs.iter().enumerate() {
                    let a = light(frame, u + dx, v + dy) as f32;
                    sum += a;
                    sq += a * a;
                    dot += a * template[row * 12 + col];
                }
            }
            let var = sq - sum * sum / N as f32;
            if var >= N as f32 * 12. * 12. {
                dot / (energy * var).sqrt()
            } else {
                0.
            }
        };
        let mut best = (0., 0, 0);
        for dy in (-h / 10..=h / 10).step_by(step as usize) {
            for dx in (-w / 8..=w / 8).step_by(step as usize) {
                let score = correlation(dx, dy);
                if score > best.0 {
                    best = (score, dx, dy);
                }
            }
        }
        if best.0 < 0.5 {
            continue;
        }
        let radius = step / 2;
        for dy in best.2 - radius..=best.2 + radius {
            for dx in best.1 - radius..=best.1 + radius {
                peak = peak.max(correlation(dx, dy));
            }
        }
    }
    peak
}

pub(super) fn single_body(height: usize, rails: BodyEdges, card: RectI) -> bool {
    // ItemTooltipTemplate (49777): MainStack 450. Both rail ends must
    // describe this card, rather than a potential adjacent comparison.
    let px = |n: i32| (n * height as i32 + 600) / 1200;
    rails.left_top == rails.right_top
        && (px(420)..=px(480)).contains(&(rails.right - rails.left))
        && (rails.left - card.x).abs() <= px(24)
        && (rails.right - card.x - card.w).abs() <= px(24)
}

pub(super) fn find(frame: &Frame<'_>, rails: BodyEdges, card: RectI) -> Option<Match> {
    if !single_body(frame.height, rails, card) {
        return None;
    }
    let (width, height) = (frame.width as i32, frame.height as i32);
    let px = |n: i32| (n * height + 600) / 1200;
    // MainStack inset 11, ItemIcon 115 x 157, right 8 and top -8.
    let center = (
        rails.right - px(11 + 8 + 115 / 2),
        rails.right_top + px(11 - 8 + 157 / 2),
    );
    if center.0 < px(30)
        || center.0 + px(30) >= width
        || center.1 < px(45)
        || center.1 + px(45) >= height
    {
        return None;
    }
    let mut found = None;
    let mut remaining = 8;
    let radius = px(2);
    // Native inventory, paper doll and crafting item buttons range from
    // 70 x 102 to 100 x 140. Search both sides without a page preference.
    for (anchor, sign) in [(rails.left, -1), (rails.right, 1)] {
        let at = |distance: i32| anchor + sign * distance;
        let limit = if sign < 0 { anchor } else { width - 1 - anchor };
        if limit < px(60) + radius {
            continue;
        }
        let horizontal = |y: i32, dir: i32| {
            edge(|i| {
                let x = at(px(32) + px(26) * i / 15);
                light(frame, x, y) - light(frame, x, y - dir * radius)
            })
        };
        // Examine the outer steps independently. The inner edge of the
        // bottom bar also rises and must not replace the actual top.
        // The tooltip may sit above or below its source. Include one button
        // and a gap on each end, but not unrelated items farther down a panel.
        let margin = px(150 + 80);
        let mut next = radius.max(rails.left_top - margin);
        let end = (height - radius).min(card.y + card.h + margin);
        while next + px(88) < end {
            let Some(t) = (next..end - px(88)).find(|&y| horizontal(y, 1)) else {
                break;
            };
            next = t + radius + 1;
            let Some(y) = (t + px(88)..(t + px(150)).min(end))
                .rev()
                .find(|&y| horizontal(y, -1))
            else {
                continue;
            };
            let h = y - t + 1;
            let vertical = |distance: i32, dir: i32| {
                edge(|i| {
                    let row = t + h * (i + 2) / 19;
                    light(frame, at(distance), row) - light(frame, at(distance - dir * radius), row)
                })
            };
            let Some(a) = (radius..=px(32)).find(|&u| vertical(u, 1)) else {
                continue;
            };
            let Some(b) = (a + px(60)..=(a + px(108)).min(limit - radius))
                .rev()
                .find(|&u| vertical(u, -1))
            else {
                continue;
            };
            let w = b - a + 1;
            if 100 * w < 58 * h || 100 * w > 80 * h {
                continue;
            }
            next = y + 1;
            if remaining == 0 {
                return None;
            }
            remaining -= 1;
            let bounds = [at(a).min(at(b)), t, w, h];
            // The fast horizontal scan only uses the part all slot widths
            // share. Check the actual width before trusting these four edges.
            if ![(t, 1), (y, -1)].into_iter().all(|(row, dir)| {
                edge(|i| {
                    let x = bounds[0] + w * (i + 2) / 19;
                    light(frame, x, row) - light(frame, x, row - dir * radius)
                })
            }) {
                continue;
            }
            let score = similarity(frame, center, bounds);
            if score >= 0.75 {
                if found.is_some() {
                    return None;
                }
                found = Some(Match { bounds, score });
            }
        }
    }
    // A second plausible match above the weaker threshold already vetoes
    // identification. An isolated match still has to clear the higher bar.
    found.filter(|m| m.score >= 0.80)
}
