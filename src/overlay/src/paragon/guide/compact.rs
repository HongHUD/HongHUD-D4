use super::{Frame, RectI};

// The gamepad selects a node without a mouse position. Match the two vertical
// bevels in the playfield, including when bright terrain shows through the card.
// The grooves have higher shoulders on both sides. Require a horizontal edge
// across the same span to distinguish them from borders and node columns.
pub(super) fn board_card(frame: &Frame<'_>, clip: RectI) -> Option<RectI> {
    let (w, h) = (frame.width as i32, frame.height as i32);
    let step = (h / 160).max(2);
    let d = ((h + 135) / 270).max(2);
    let left = (clip.x - h / 2).max(d);
    let right = (clip.x + clip.w + h / 2).min(w - d - 1);
    let top = (clip.y - h / 4).max(4 * step);
    let bottom = (clip.y + clip.h + h / 4).min(h - 4 * step);
    let rail = |x: i32, y: i32| {
        let (r, g, b) = frame.rgb(x as usize, y as usize);
        g < 130.
            && (b - r).abs() < 23.
            && frame.rgb((x - d) as usize, y as usize).1 - g > 20.
            && frame.rgb((x + d) as usize, y as usize).1 - g > 13.
    };
    let mut grooves = Vec::new();
    for y in (top..bottom).step_by((4 * step) as usize) {
        grooves.clear();
        for x in left..right {
            if !rail(x, y) || (-3..=3).filter(|i| rail(x, y + i * step)).count() < 6 {
                continue;
            }
            for &l in &grooves {
                let span = x - l;
                if !(h * 39 / 100..h / 2).contains(&span) {
                    continue;
                }
                let end = |sign| {
                    let mut last = y;
                    let mut pos = y;
                    while pos > step && pos < h - step && (pos - last).abs() <= 3 * step {
                        let aligned =
                            |edge: i32| (-d..=d).any(|n| rail((edge + n).clamp(d, w - d - 1), pos));
                        if aligned(l) && aligned(x) {
                            last = pos;
                        }
                        pos += sign * step;
                    }
                    last
                };
                let (t, b) = (end(-1), end(1));
                if b - t < h / 10 || t > clip.y + clip.h || b < clip.y {
                    continue;
                }
                let edge = |row: i32| {
                    (1..=20)
                        .filter(|i| {
                            let col = (l + span * i / 21) as usize;
                            (frame.rgb(col, row as usize).1 - frame.rgb(col, (row + d) as usize).1)
                                .abs()
                                > 9.
                        })
                        .count()
                        >= 16
                };
                let Some(footer) = ((b - step)..=(b + h / 12).min(h - d - 1))
                    .rev()
                    .find(|&row| edge(row))
                else {
                    continue;
                };
                // Resolve the outside lip to the last metal row. Using the
                // search margin as part of the card hides unobstructed rings.
                let Some(foot) = ((b - step)..=(footer + d).min(h - 2)).rev().find(|&row| {
                    let mut falling = 0;
                    let mut changed = 0;
                    let mut samples = 0;
                    for col in ((l + d)..(x - d)).step_by(d as usize) {
                        let green = frame.rgb(col as usize, row as usize).1;
                        let below = frame.rgb(col as usize, (row + 1) as usize).1;
                        changed += i32::from((green - below).abs() > 9.);
                        falling += i32::from(green > 32. && green - below > 9.);
                        samples += 1;
                    }
                    samples > 0 && falling * 2 >= samples && changed * 3 >= samples * 2
                }) else {
                    continue;
                };
                let head = ((t - h / 12).max(0)..=t)
                    .find(|&row| edge(row))
                    .unwrap_or(t);
                return Some(RectI {
                    x: l - 3 * d,
                    y: head - d,
                    w: span + 6 * d,
                    h: foot + 1 - (head - d),
                });
            }
            grooves.push(x);
        }
    }
    None
}

// The controller centres the selected socket in the sidebar. Its short
// action card has no long, uninterrupted grooves like a normal node card.
// Find both outer bevels next to the selection, then measure their shared
// header and footer. The search window itself must never hide a node.
pub(super) fn sidebar_socket(frame: &Frame<'_>, clip: RectI) -> Option<RectI> {
    let (w, h) = (frame.width as i32, frame.height as i32);
    let (cx, cy) = (clip.x + clip.w / 2, h / 2);
    let d = ((h + 135) / 270).max(2);
    let green = |x: i32, y: i32| frame.rgb(x as usize, y as usize).1;
    let bevel = |x: i32, inward: i32| {
        if x < d || x >= w - d { return None; }
        let mut hits = 0;
        let mut rows = 0;
        for y in (cy - h * 13 / 100..=cy - h / 20).step_by((h / 120).max(1) as usize) {
            let lip = green(x + inward * (d / 2), y);
            if lip >= 44. && lip - green(x, y) > 18. && lip - green(x + inward * d, y) > 13. {
                hits += 1;
            }
            rows += 1;
        }
        (hits * 3 >= rows * 2).then_some((hits, x))
    };
    for dir in [-1, 1] {
        // Only the strongest pair can trigger the horizontal edge search.
        let Some((_, near)) = (h / 60..h / 14)
            .filter_map(|n| bevel(cx + dir * n, dir)).max() else { continue };
        let Some((_, far)) = (h * 37 / 100..=h * 41 / 100)
            .filter_map(|n| bevel(near + dir * n, -dir)).max() else { continue };
        let (left, span) = (near.min(far), (near - far).abs());
        let edge = |y, delta| (1..=20).filter(|i| {
            let x = left + span * i / 21;
            let lip = green(x, y);
            lip >= 44. && lip - green(x, y + delta) > 18.
        }).count() >= 16;
        let top = (cy - h / 5..=cy - h / 8).find(|&y| edge(y, d));
        let bottom = (cy - h / 14..=cy - h / 50).rev().find(|&y| edge(y, 1));
        if let (Some(t), Some(b)) = (top, bottom) {
            if (h * 8 / 100..=h * 14 / 100).contains(&(b - t)) {
                return Some(RectI { x: left, y: t, w: span + 1, h: b - t + 1 });
            }
        }
    }
    None
}

// A compact socket tooltip has a warm inner bevel and a separate footer.
// The normal cool rails can each be interrupted for most of its height.
// Check a narrow band next to the cursor for a *pair* of warm rails,
// a flat title area and the metal top and bottom edges, on the same card.
pub(super) fn compact_card(frame: &Frame<'_>, cx: i32, cy: i32) -> Option<RectI> {
    let h = frame.height as i32;
    let w = frame.width as i32;
    let unit = (h / 280).max(2);
    if !(0..h).contains(&cy) {
        return None;
    }
    let y = cy - h * 8 / 100;
    if h < 720 || y < h / 18 || !(0..w).contains(&cx) {
        return None;
    }
    let rail = |x: i32, side: i32| {
        if x < unit || x >= w - unit {
            return false;
        }
        let check = |yy: i32| {
            let (r, g, b) = frame.rgb(x as usize, yy as usize);
            let (a, c, d) = frame.rgb((x + side * unit) as usize, yy as usize);
            g > 44.0 && (r - g).abs() <= 10.0 && (g - b).abs() < 23.0 && g - a.max(c).max(d) > 18.0
        };
        (check(y) || check(y + 1)) && (-3..=6).filter(|i| check(y + i * unit * 2)).count() >= 6
    };
    for dir in [-1, 1] {
        for distance in h / 60..=h / 32 {
            let near = cx + dir * distance;
            if !rail(near, -dir) {
                continue;
            }
            for width in h * 37 / 100..=h * 39 / 100 {
                let far = near + dir * width;
                if !rail(far, dir) {
                    continue;
                }
                let l = near.min(far);
                let row = |j: i32, yy: i32| frame.rgb((l + width * j / 18) as usize, yy as usize).1;
                if (-2..=3)
                    .filter(|i| {
                        (5..=16)
                            .filter(|&j| (23.0..=40.0).contains(&row(j, y + i * unit)))
                            .count()
                            >= 10
                    })
                    .count()
                    < 4
                {
                    continue;
                }
                let edge = |yy: i32| (1..=17).filter(|&j| row(j, yy) >= 49.0).count() >= 13;
                let top = (y - h / 26..=y - h / 50).find(|&yy| edge(yy));
                let bottom = (cy - h / 31..=cy - h / 95).rev().find(|&yy| edge(yy));
                if let (Some(t), Some(b)) = (top, bottom) {
                    if (h * 8 / 100..=h / 10).contains(&(b - t)) {
                        let pad = unit * 3;
                        return Some(RectI {
                            x: l - pad,
                            y: t - unit,
                            w: width + 2 * pad,
                            h: b - t + 2 * unit,
                        });
                    }
                }
            }
        }
    }
    None
}
