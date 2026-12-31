//! Bound the visible hover card before masking the measured board.
use super::{compact, Field, Frame, ParagonView, RectI};

pub(super) fn board_tooltip(frame: &Frame<'_>, field: Field, cursor: (f32, f32), view: &ParagonView) -> Option<RectI> {
    if view.marks.is_empty() && view.observed_board().is_none() {
        return None;
    }
    if cursor.0 < 0. || cursor.1 < 0. {
        compact::board_card(frame, field.clip).or_else(|| {
            if field.full { return None; }
            compact::sidebar_socket(frame, field.clip)
        })
    } else {
        hover_card(frame, cursor)
    }
}

// Node tooltips use two long metal rails and a flat, dark text area. Look for
// both rails at the same height before masking any of the underlying grid.
pub(super) fn hover_card(frame: &Frame<'_>, cursor: (f32, f32)) -> Option<RectI> {
    let h = frame.height as i32;
    let w = frame.width as i32;
    let (cx, cy) = (cursor.0 as i32, cursor.1 as i32);
    let step = (h / 160).max(2);
    let offset = (h / 280).max(2);
    let rail = |x: i32, y: i32, side: i32| {
        let (r, g, b) = frame.rgb(x as usize, y as usize);
        let (a, c, d) = frame.rgb((x + side * offset) as usize, y as usize);
        g > 44.0 && g >= r - 2.0 && (g - b).abs() < 23.0 && g - a.max(c).max(d) > 18.0
    };
    let left = (cx - h * 7 / 10).max(offset);
    let right = (cx + h * 7 / 10).min(w - offset - 1);
    let top = (cy - h * 6 / 10).max(4 * step);
    let bottom = (cy + h * 6 / 10).min(h - 4 * step);
    for y in (top..bottom).step_by((4 * step) as usize) {
        let strong = |x, side| rail(x, y, side) && (-3..=3).filter(|i| rail(x, y + i * step, side)).count() >= 6;
        let lefts: Vec<_> = (left..right).step_by(2).filter(|&x| strong(x, -1)).collect();
        if lefts.is_empty() { continue; }
        for r in (left..right).step_by(2).filter(|&x| strong(x, 1)) {
            for &l in &lefts {
                let width = r - l;
                if !(h * 35 / 100..=h * 52 / 100).contains(&width) { continue; }
                let flat_rows = (-2..=2).filter(|i| {
                    let level = |j| {
                        let (rr, gg, bb) = frame.rgb((l + width * j / 14) as usize, (y + i * step) as usize);
                        rr.max(gg).max(bb) as i32
                    };
                    let base = level(2);
                    (19..=65).contains(&base) && (3..=12).filter(|&j| (level(j) - base).abs() <= 6).count() >= 8
                }).count();
                if flat_rows < 3 { continue; }
                let end = |dir: i32| {
                    let mut pos = y;
                    let mut last = pos;
                    while pos > step && pos < h - step && (pos - last).abs() <= 3 * step {
                        if (-1..=1).any(|dx| rail((l + dx).clamp(offset, w-offset-1), pos, -1))
                            && (-1..=1).any(|dx| rail((r + dx).clamp(offset, w-offset-1), pos, 1)) { last = pos; }
                        pos += dir * step;
                    }
                    last
                };
                let (t, b) = (end(-1), end(1));
                if b - t >= h / 14 {
                    // The action footer has a separate frame below the description.
                    // Follow its neutral horizontal metal edge across the card.
                    let limit = (b + h / 10).min(h - offset - 1);
                    let footer = (b + 2 * step..=limit).rev().find(|&y| {
                        let edge = |j: i32, y: i32| {
                            let x = l + width * j / 21;
                            if !(0..w).contains(&x) || !(0..h - offset).contains(&y) { return false; }
                            let x = x as usize;
                            let (r, g, blue) = frame.rgb(x, y as usize);
                            let (_, below, _) = frame.rgb(x, (y + offset) as usize);
                            g >= 32.0 && r <= g + 10.0 && (g - blue).abs() < 24.0 && g - below > 10.0
                        };
                        if (1..=20).filter(|&j| edge(j, y)).count() < 16 { return false; }
                        // A board seam may extend past just one side of the
                        // card. Its brightest row can vary by a pixel.
                        let continues = |a, b| {
                            (-1..=1).any(|dy| edge(a, y + dy) && edge(b, y + dy))
                        };
                        !continues(-2, -1) && !continues(22, 23)
                    }).unwrap_or(b);
                    return Some(RectI { x: l-offset, y: t-step, w: width+2*offset, h: footer-t+2*step });
                }
            }
        }
    }
    compact::compact_card(frame, cx, cy)
}
