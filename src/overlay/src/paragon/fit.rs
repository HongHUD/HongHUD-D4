//! Match observed nodes to client boards, then refine the pose from measured rims.
use super::{Alignment, Atlas, Field, Frame, Grid, GridFit, Match, Rotated, SIDE, SOCKET};
use crate::icon_rim::{RimFrame, RimShape};

impl Grid {
    pub(super) fn score(&self, x: i32, y: i32, model: &Rotated<'_>) -> Option<f32> {
        self.score_board(x, y, model, false)
    }

    pub(super) fn score_board(&self, x: i32, y: i32, model: &Rotated<'_>, preview: bool) -> Option<f32> {
        let xmin = (-x).max(0) as usize;
        let ymin = (-y).max(0) as usize;
        let xmax = (self.cols as i32 - x).clamp(0, SIDE as i32) as usize;
        let ymax = (self.rows as i32 - y).clamp(0, SIDE as i32) as usize;
        if xmin >= xmax || ymin >= ymax {
            return None;
        }
        let (mut yes, mut no, mut color) = (0.0, 0.0, 0.0);
        let (mut positives, mut negatives) = (0, 0);
        for r in ymin..ymax {
            for c in xmin..xmax {
                let sample = self.cells[(y + r as i32) as usize * self.cols + (x + c as i32) as usize];
                let Some(cell) = sample else { continue };
                let kind = model.cells[r * SIDE + c];
                if kind == 0 {
                    no += cell.presence;
                    negatives += 1;
                } else {
                    yes += cell.presence;
                    positives += 1;
                    color += match kind {
                        2 => cell.blue * 0.18 - cell.gold * 0.10,
                        3 | 4 | SOCKET => cell.gold * 0.14 - cell.blue * 0.10,
                        1 => -(cell.blue + cell.gold) * 0.10,
                        _ => 0.0,
                    };
                }
            }
        }
        if positives < 13 || negatives < 15 || positives + negatives < 53 {
            return None;
        }
        let yes = yes / positives as f32;
        let no = no / negatives as f32;
        let contrast = yes - no;
        let (max_background, min_contrast) = if preview { (0.67, 0.36) } else { (0.12, 0.90) };
        if yes < 0.63 || no > max_background || contrast < min_contrast {
            return None;
        }
        Some(contrast + color / positives as f32 + ((positives + negatives) as f32 / 235.0).min(1.0) * 0.28)
    }

    pub(super) fn point(&self, x: i32, y: i32) -> (f32, f32) {
        (self.x + x as f32 * self.pitch, self.y + y as f32 * self.pitch)
    }
}

fn match_boards<'a>(
    grid: &Grid,
    models: &'a [Rotated<'a>],
    sx: Option<i32>,
    sy: Option<i32>,
) -> Vec<Match<'a>> {
    let origins = |length, seam: Option<i32>| {
        (3 - SIDE as i32..=length as i32 - 3)
            .filter(move |i| seam.is_none_or(|s| (i - s).rem_euclid(SIDE as i32) == 0))
    };
    let mut matches = Vec::new();
    for y in origins(grid.rows, sy) {
        for x in origins(grid.cols, sx) {
            if let Some(best) = match_board(grid, models, x, y) {
                matches.push(best);
            }
        }
    }
    matches.sort_unstable_by(|a, b| b.score.total_cmp(&a.score));
    matches
}

pub(super) fn match_board<'a>(grid: &Grid, models: &'a [Rotated<'a>], x: i32, y: i32) -> Option<Match<'a>> {
    let mut best = None;
    let mut rival = f32::MIN;
    for board in models {
        if let Some(score) = grid.score(x, y, board) {
            if best.as_ref().is_none_or(|m: &Match<'_>| score > m.score) {
                if let Some(previous) = &best {
                    rival = previous.score;
                }
                best = Some(Match { x, y, board, score });
            } else {
                rival = rival.max(score);
            }
        }
    }
    best.filter(|m| m.score - rival > 0.12)
}

fn median(values: &mut [f32]) -> f32 {
    values.sort_unstable_by(f32::total_cmp);
    values[values.len() / 2]
}

fn fit_axis(samples: &[(i32, f32)], anchor: f32, pitch: f32) -> (f32, f32) {
    if samples.len() < 4 {
        return (anchor, pitch);
    }
    let mut slopes = Vec::new();
    for (i, &(cell, offset)) in samples.iter().enumerate() {
        for &(other_cell, other_offset) in &samples[..i] {
            let span = cell - other_cell;
            if span.abs() >= 4 {
                slopes.push((offset - other_offset) / span as f32);
            }
        }
    }
    let correction = if slopes.is_empty() { 0.0 } else { median(&mut slopes).clamp(-pitch * 0.045, pitch * 0.045) };
    let mut offsets: Vec<_> = samples.iter().map(|&(cell, delta)| delta - correction * cell as f32).collect();
    (anchor + median(&mut offsets), pitch + correction)
}

fn board_rail(
    frame: &Frame<'_>,
    field: Field,
    position: f32,
    along: f32,
    pitch: f32,
    vertical: bool,
    visible: &impl Fn(f32, f32, f32) -> bool,
) -> Option<f32> {
    let reach = (pitch * 0.58).round() as i32;
    let mut best = (0.0, 0.0);
    for offset in -reach..=reach {
        let across = position + offset as f32;
        let mut count = 0;
        let mut sum = 0.0;
        let mut red = 0;
        for cell in (1..20).filter(|cell| *cell != 10) {
            let axis = along + cell as f32 * pitch;
            let (x, y) = if vertical { (across, axis) } else { (axis, across) };
            if field.covers(x, y, frame) && visible(x, y, 0.0) {
                count += 1;
                let (r, g, b) = frame.rgb(x.round() as usize, y.round() as usize);
                let strength = r - g.max(b);
                if r > 65.0 && strength > 33.0 {
                    sum += strength;
                    red += 1;
                }
            }
        }
        if count >= 10 && red * 2 >= count {
            let score = sum / count as f32;
            if score > best.0 {
                best = (score, across);
            }
        }
    }
    (best.0 > 0.0).then_some(best.1)
}

pub(super) fn refine_grid(frame: &Frame<'_>, field: Field, grid: &Grid, boards: &[Match<'_>]) -> Alignment {
    refine_grid_visible(frame, field, grid, boards, |_, _, _| true)
}

pub(super) fn refine_grid_visible(frame: &Frame<'_>, field: Field, grid: &Grid, boards: &[Match<'_>],
                       visible: impl Fn(f32, f32, f32) -> bool) -> Alignment {
    let rims = RimFrame { pixels: frame.pixels, width: frame.width, height: frame.height };
    let scale = grid.pitch * 0.39 / 16.7;
    let mut samples: Vec<(i32, f32, i32, f32, f32)> = Vec::new();
    let mut visited = 0;
    'boards: for m in boards {
        for (i, &kind) in m.board.cells.iter().enumerate() {
            if kind != 1 {
                continue;
            }
            let (col, row) = (m.x + (i % SIDE) as i32, m.y + (i / SIDE) as i32);
            let (x, y) = grid.point(col, row);
            let margin = grid.pitch * 0.48;
            if !visible(x, y, margin) || !field.covers(x - margin, y - margin, frame) || !field.covers(x + margin, y + margin, frame)
                || !field.covers(x + margin, y - margin, frame)
            {
                continue;
            }
            visited += 1;
            if visited % 5 != 1 {
                continue;
            }
            if let Some((rim, _)) = rims.locate(RimShape::Circle, x, y, scale) {
                let (dx, dy) = (rim.x - x, rim.y - y);
                if dx.hypot(dy) <= grid.pitch * 0.145 {
                    samples.push((col, dx, row, dy, rim.rx));
                }
            }
            if samples.len() == 18 {
                break 'boards;
            }
        }
    }
    // Every plain node on a board shares one rim radius. A fit that locked onto a
    // different feature - an outer socket ring, a neighbouring cell border - reports
    // a visibly different radius, and its centre would drag the pitch fit, so drop
    // those before fitting.
    if samples.len() >= 4 {
        let mut radii: Vec<f32> = samples.iter().map(|s| s.4).collect();
        let typical = median(&mut radii);
        let tolerance = (typical * 0.05).max(1.2);
        samples.retain(|s| (s.4 - typical).abs() <= tolerance);
    }
    let xs: Vec<(i32, f32)> = samples.iter().map(|s| (s.0, s.1)).collect();
    let ys: Vec<(i32, f32)> = samples.iter().map(|s| (s.2, s.3)).collect();
    let (mut x, mut step_x) = fit_axis(&xs, grid.x, grid.pitch);
    let (mut y, mut step_y) = fit_axis(&ys, grid.y, grid.pitch);
    // The dormant board has dim rims. Its two outer rails can still give
    // the origin and pitch even when the fit has too few good node samples.
    if samples.len() < 6 {
        for vertical in [true, false] {
            if let Some((origin, pitch)) = boards.iter().find_map(|m| {
                let (bx, by) = grid.point(m.x, m.y);
                let (across, along, index) = if vertical { (bx, by, m.x) } else { (by, bx, m.y) };
                let first = board_rail(frame, field, across - grid.pitch * 0.5, along, grid.pitch, vertical, &visible)?;
                let last = board_rail(frame, field, across + grid.pitch * 20.5, along, grid.pitch, vertical, &visible)?;
                let pitch = (last - first) / SIDE as f32;
                ((pitch / grid.pitch - 1.0).abs() < 0.06)
                    .then_some((first + (0.5 - index as f32) * pitch, pitch))
            }) {
                if vertical {
                    (x, step_x) = (origin, pitch);
                } else {
                    (y, step_y) = (origin, pitch);
                }
            }
        }
    }
    Alignment { x, y, step_x, step_y }
}

#[cfg(test)]
pub(super) fn locate<'a>(
    frame: &Frame<'_>,
    field: Field,
    models: &'a [Rotated<'a>],
) -> Option<(Alignment, Vec<Match<'a>>)> {
    let grid = frame.grid(field)?;
    locate_grid(frame, field, models, &grid, None).map(|(a, m, _)| (a, m))
}

pub(super) fn locate_grid<'a>(
    frame: &Frame<'_>, field: Field, models: &'a [Rotated<'a>], grid: &Grid, atlas: Option<&Atlas>,
) -> Option<GridFit<'a>> {
    let mut matches = grid.point_matches(frame, field, models, None, |x, y| grid.point(x, y));
    let origin = atlas.and_then(|a| a.origin(grid));
    if !matches.is_empty() {
        // refine_grid takes a bounded sample of rims in board order. Keep the
        // established priority for positioning independently of identification.
        matches.sort_by_cached_key(|m| {
            std::cmp::Reverse(grid.score(m.x, m.y, m.board).map(f32::to_bits))
        });
        return Some((refine_grid(frame, field, grid, &matches), matches, origin));
    }
    if let Some(origin) = origin {
        let matches = match_boards(grid, models, Some(origin.0), Some(origin.1));
        if !matches.is_empty() {
            return Some((refine_grid(frame, field, grid, &matches), matches, Some(origin)));
        }
    }
    let sx = frame.seam(field, grid.x, grid.pitch, grid.cols, true);
    let sy = frame.seam(field, grid.y, grid.pitch, grid.rows, false);
    let mut matches = match_boards(&grid, models, sx, sy);
    // At high zoom an allocated connection can look like a board seam. Let
    // the board's node layout establish the origin when that estimate fails.
    if matches.is_empty() && (sx.is_some() || sy.is_some()) {
        matches = match_boards(&grid, models, None, None);
    }
    let anchor = matches.first()?;
    let (ax, ay) = (anchor.x, anchor.y);
    matches.retain(|m| (m.x - ax) % SIDE as i32 == 0 && (m.y - ay) % SIDE as i32 == 0);
    let alignment = refine_grid(frame, field, &grid, &matches);
    Some((alignment, matches, None))
}

pub(super) fn match_visible_slots<'a>(
    frame: &Frame<'_>,
    field: Field,
    alignment: &Alignment,
    models: &'a [Rotated<'a>],
) -> Vec<Match<'a>> {
    let clip = field.clip;
    let x0 = ((clip.x as f32 - alignment.x) / alignment.step_x).ceil() as i32;
    let y0 = ((clip.y as f32 - alignment.y) / alignment.step_y).ceil() as i32;
    let cols = (clip.w as f32 / alignment.step_x).ceil() as usize;
    let rows = (clip.h as f32 / alignment.step_y).ceil() as usize;
    let mut cells = Vec::with_capacity(cols * rows);
    let pitch = alignment.pitch();
    for row in 0..rows {
        for col in 0..cols {
            let (x, y) = alignment.point(x0 + col as i32, y0 + row as i32);
            cells.push(frame.cell(x, y, pitch, field));
        }
    }
    let (x, y) = alignment.point(x0, y0);
    let grid = Grid { x, y, pitch, cols, rows, cells };
    // The refined horizontal and vertical steps may differ. Use the same
    // centres for the rim test and for the contrast samples taken above.
    let mut matches = grid.point_matches(frame, field, models, Some((-x0, -y0)), |col, row| {
        alignment.point(x0 + col, y0 + row)
    });
    if matches.is_empty() {
        matches = match_boards(&grid, models, Some(-x0), Some(-y0));
    }
    for m in &mut matches {
        m.x += x0;
        m.y += y0;
    }
    matches
}
