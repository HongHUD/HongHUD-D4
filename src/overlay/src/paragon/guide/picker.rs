//! Board picker and preview evidence, including the observed parent gate.
use super::{
    gate_cell, match_board, models_for, Alignment, BuildData, BuildVariant, Field, Frame, Gate, Grid,
    Match, Modal, ParagonBoard, ParagonConnection, Portal, PreviewMask, RectI, Rotated, SIDE, SIDES,
};

pub(super) fn area(x: f32, y: f32, w: f32, h: f32) -> RectI {
    RectI {
        x: (x - w * 0.5).round() as i32,
        y: (y - h * 0.5).round() as i32,
        w: w.round() as i32,
        h: h.round() as i32,
    }
}

pub(super) fn modal(frame: &Frame<'_>, field: Field) -> Option<Modal> {
    let (w, h) = (frame.width as f32, frame.height as f32);
    if w < h * 1.2 {
        return None;
    }
    let button = |x, y| area(x, y, h * 0.118, h * 0.034);
    let red = |x: f32, y: f32| {
        let count = [-0.047, -0.040, 0.040, 0.047]
            .into_iter()
            .flat_map(|dx| [-0.008, 0.0, 0.008].into_iter().map(move |dy| (dx, dy)))
            .filter(|(dx, dy)| {
                let (r, g, b) =
                    frame.rgb((x + dx * h).round() as usize, (y + dy * h).round() as usize);
                r > 60.0 && r - g.max(b) > 33.0
            })
            .count();
        count
    };
    let picker_title = w - h * 0.306;
    let light_header = [-0.22, -0.18, -0.12, 0.12, 0.18, 0.22]
        .into_iter()
        .filter(|dx| {
            let (r, g, b) = frame.rgb(
                (picker_title + dx * h).round() as usize,
                (h * 0.113).round() as usize,
            );
            r.min(g).min(b) > 141.0
        })
        .count()
        >= 5;
    let picker_preview = w - h * 0.376;
    let picker_close = w - h * 0.238;
    if light_header {
        // Controller prompts have small colored Y and B badges instead of button backgrounds.
        let badge = |offset: f32, yellow: bool| {
            [-0.004, 0.0, 0.004].into_iter().flat_map(|dx| {
                [-0.004, 0.0, 0.004].into_iter().map(move |dy| (dx, dy))
            }).filter(|(dx, dy)| {
                let (r, g, b) = frame.rgb((w - h * (offset + dx)) as usize, (h * (0.875 + dy)) as usize);
                if yellow { r > 135.0 && g > 95.0 && g - b > 50.0 }
                else { r > 130.0 && r - g.max(b) > 70.0 }
            }).count() >= 5
        };
        let controller = badge(0.377, true) && badge(0.281, false);
        if controller || (red(picker_preview, h * 0.872) >= 7 && red(picker_close, h * 0.872) >= 7) {
            return Some(Modal::Picker {
                name: area(picker_title, h * 0.368, h * 0.35, h * 0.057),
                preview: if controller { area(w - h * 0.356, h * 0.875, h * 0.074, h * 0.031) }
                         else { button(picker_preview, h * 0.872) },
                controller,
            });
        }
    }
    if !field.full {
        return None;
    }
    let x = w * 0.5;
    let y = h * 0.972;
    let preview_title = (-45..=45)
        .step_by(3)
        .flat_map(|dx| (-7..=7).step_by(2).map(move |dy| (dx, dy)))
        .filter(|(dx, dy)| {
            let (r, g, b) = frame.rgb(
                (x + *dx as f32 * h / 1000.0).round() as usize,
                (h * 0.120 + *dy as f32 * h / 1000.0).round() as usize,
            );
            r.min(g).min(b) >= 135.0
        })
        .count()
        >= 25;
    if !preview_title {
        return None;
    }
    if red(x - h * 0.137, y) >= 8 && red(x, y) >= 8 && red(x + h * 0.137, y) >= 8 {
        Some(Modal::Preview {
            rotate: button(x, y),
            attach: Some(button(x - h * 0.137, y)),
        })
    } else if red(x - h * 0.069, y) >= 8 && red(x + h * 0.069, y) >= 8 {
        Some(Modal::Preview {
            rotate: button(x - h * 0.069, y),
            attach: None,
        })
    } else {
        None
    }
}

// The controller centers the selected gate on screen. Identify the board behind
// that gate with the picker panel excluded from the lattice samples.
pub(super) fn controller_portal(frame: &Frame<'_>, mut field: Field, build: &BuildData, variant: &BuildVariant) -> Option<Portal> {
    let (cx, cy) = (frame.width as f32 * 0.5, frame.height as f32 * 0.5);
    field.clip.w = (frame.width as f32 - frame.height as f32 * 0.60) as i32 - field.clip.x;
    if field.clip.w <= 0 || !field.covers(cx, cy, frame) { return None; }
    let mut grid = frame.grid(field)?;
    let mut col = ((cx - grid.x) / grid.pitch).round() as i32;
    let mut row = ((cy - grid.y) / grid.pitch).round() as i32;
    let (x, y) = grid.point(col, row);
    if (x - cx).hypot(y - cy) > grid.pitch * 0.4 { return None; }
    let models = models_for(build);
    let mut parents = gate_parents(frame, field, &mut grid, col, row, &models);
    // A guide mismatch is not a reason to change the observed lattice. Only
    // retry when none of the four sides identifies any board at this pitch.
    if parents.iter().all(Option::is_none) {
        grid = frame.picker_double_pitch(field, &grid, col, row)?;
        col = col.div_euclid(2);
        row = row.div_euclid(2);
        parents = gate_parents(frame, field, &mut grid, col, row, &models);
        let mut sides = parents.iter().enumerate().filter(|(_, board)| board.is_some());
        let (side, _) = sides.next()?;
        if sides.next().is_some() { return None; }
        // The red seam must run just outside the selected edge of that parent.
        let [dx, dy] = SIDES[side];
        let aligned = if dx != 0 {
            frame.seam(field, grid.x, grid.pitch, grid.cols, true) == Some(col + i32::from(dx > 0))
        } else {
            frame.seam(field, grid.y, grid.pitch, grid.rows, false) == Some(row + i32::from(dy > 0))
        };
        if !aligned { return None; }
    }
    let mut candidates = variant.paragon.iter()
        .flat_map(|child| child.incoming().map(move |link| (child, link)))
        .filter_map(|(child, link)| {
            let side = SIDES.iter().position(|direction| *direction == link.direction)?;
            let parent = parents[side]?;
            let planned = variant.paragon.iter().find(|b| b.id == link.parent)?;
            (parent.id == planned.id && parent.rotation == planned.rotation).then(|| Portal {
                target: child.id.clone(), side, x, y, pitch: grid.pitch,
                facing: grid.point(col + SIDES[side][0], row + SIDES[side][1]),
            })
        });
    let portal = candidates.next()?;
    candidates.next().is_none().then_some(portal)
}

fn gate_parents<'a>(
    frame: &Frame<'_>, field: Field, grid: &mut Grid, col: i32, row: i32, models: &'a [Rotated<'a>],
) -> [Option<&'a Rotated<'a>>; 4] {
    // The menu dims the node interiors; their circular rims remain visible.
    for i in 0..grid.cells.len() {
        let (x, y) = grid.point((i % grid.cols) as i32, (i / grid.cols) as i32);
        if let Some(cell) = &mut grid.cells[i] {
            if frame.shows_rim(x, y, grid.pitch, false, field) {
                cell.presence = 1.0;
            }
        }
    }
    std::array::from_fn(|side| {
        let (gx, gy) = gate_cell(side);
        match_board(grid, models, col - gx, row - gy).map(|m| m.board)
    })
}

fn border(
    frame: &Frame<'_>,
    mask: &PreviewMask,
    position: f32,
    along: f32,
    pitch: f32,
    vertical: bool,
) -> bool {
    let mut visible = 0;
    let mut pale = 0;
    for slot in (1..20).filter(|&i| i != 10) {
        let axis = along + slot as f32 * pitch;
        let sample = |p| if vertical { (p, axis) } else { (axis, p) };
        let (x, y) = sample(position);
        if !mask.visible(frame, x, y, 0.0) {
            continue;
        }
        visible += 1;
        let reach = (pitch * 0.12).ceil() as i32;
        if (-reach..=reach).any(|shift| {
            let (x, y) = sample(position + shift as f32);
            if !mask.visible(frame, x, y, 0.0) {
                return false;
            }
            let (r, g, b) = frame.rgb(x.round() as usize, y.round() as usize);
            r.min(g).min(b) > 68.0 && r.max(g).max(b) - r.min(g).min(b) < 23.0
        }) {
            pale += 1;
        }
    }
    visible >= 7 && pale * 3 >= visible * 2
}

pub(super) fn preview_field(frame: &Frame<'_>) -> Field {
    let h = frame.height as f32;
    Field {
        full: false,
        clip: RectI {
            x: (h * 0.01) as i32,
            y: (h * 0.07) as i32,
            w: frame.width as i32 - (h * 0.02) as i32,
            h: (h * 0.946).round() as i32 - (h * 0.07) as i32,
        },
    }
}

pub(super) fn preview_title_covers(frame: &Frame<'_>, x: f32, y: f32) -> bool {
    let h = frame.height as f32;
    (x - frame.width as f32 * 0.5).abs() < h * 0.225 && (h * 0.098..=h * 0.168).contains(&y)
}

pub(super) fn square_preview(alignment: &Alignment, col: i32, row: i32) -> (f32, f32, f32) {
    // The rim fit estimates separate axis steps. The preview track needs a
    // square lattice. Preserve the fitted centre when averaging the steps,
    // otherwise the full scale discrepancy accumulates at the far gate.
    let mid = (SIDE / 2) as i32;
    let (cx, cy) = alignment.point(col + mid, row + mid);
    let pitch = alignment.pitch();
    let radius = mid as f32 * pitch;
    (cx - radius, cy - radius, pitch)
}

pub(super) fn preview_model<'a>(
    frame: &Frame<'_>,
    models: &'a [Rotated<'a>],
    mask: &PreviewMask,
) -> Option<(&'a Rotated<'a>, f32, f32, f32)> {
    let h = frame.height as f32;
    let field = mask.field;
    let pitch = h * 0.03132;
    let centered = (
        frame.width as f32 * 0.5 - pitch * 10.0,
        h * 0.499 - pitch * 10.0,
    );
    let white_frame = |x, y, pitch| {
        [-0.5, 20.5]
            .into_iter()
            .any(|edge| border(frame, mask, x + edge * pitch, y, pitch, true))
            && [-0.5, 20.5]
                .into_iter()
                .any(|edge| border(frame, mask, y + edge * pitch, x, pitch, false))
    };
    let compare = |grid: &Grid, origins: &[(i32, i32)]| {
        let mut best: Option<(f32, &Rotated<'_>, i32, i32)> = None;
        let mut second = f32::NEG_INFINITY;
        for &(col, row) in origins {
            for model in models {
                if let Some(score) = grid.score_board(col, row, model, true) {
                    if best.is_none_or(|(high, ..)| score > high) {
                        if let Some((high, ..)) = best {
                            second = high;
                        }
                        best = Some((score, model, col, row));
                    } else {
                        second = second.max(score);
                    }
                }
            }
        }
        let (_, model, col, row) = best.filter(|(score, ..)| score - second > 0.11)?;
        let matched = Match { x: col, y: row, board: model, score: 0.0 };
        let alignment = super::refine_grid_visible(frame, field, grid, &[matched], |x,y,m| mask.visible(frame,x,y,m));
        let (x, y, pitch) = square_preview(&alignment, col, row);
        Some((model, x, y, pitch))
    };
    let sample_board = |x, y, pitch| {
        let grid = Grid {
            x,
            y,
            pitch,
            cols: SIDE,
            rows: SIDE,
            cells: (0..SIDE * SIDE)
                .map(|i| {
                    let cx = x + (i % SIDE) as f32 * pitch;
                    let cy = y + (i / SIDE) as f32 * pitch;
                    if !mask.visible(frame, cx, cy, pitch * 0.44) { None } else { frame.cell(cx, cy, pitch, field) }
                })
                .collect(),
        };
        compare(&grid, &[(0, 0)])
    };
    let (x, y) = centered;
    // The preview can be panned by a few cells while keeping its original
    // zoom. Fit the pale frame itself before relying on the node periodicity.
    let find_edge = |vertical: bool, expected: f32, along: f32| {
        let step = (h * 0.0035).round().max(2.0) as i32;
        let reach = (h * 0.17) as i32;
        let score = |position: i32| {
            (-12..=12)
                .filter(|i| {
                    let axis = (along + *i as f32 * h * 0.015).round() as i32;
                    let point = |offset| {
                        if vertical {
                            (position + offset, axis)
                        } else {
                            (axis, position + offset)
                        }
                    };
                    let read = |offset| {
                        let (x, y) = point(offset);
                        mask.visible(frame, x as f32, y as f32, 0.0)
                            .then(|| frame.rgb(x as usize, y as usize))
                    };
                    let (Some((r, g, b)), Some(before), Some(after)) =
                        (read(0), read(-step), read(step))
                    else {
                        return false;
                    };
                    let gray = r.min(g).min(b);
                    let low = |(r, g, b): (f32, f32, f32)| r.min(g).min(b);
                    gray > 62.0
                        && r.max(g).max(b) - gray < 22.0
                        && gray - low(before).min(low(after)) >= 9.0
                })
                .count()
        };
        let expected = expected.round() as i32;
        (expected - reach..=expected + reach)
            .map(|pos| (score(pos), pos))
            .filter(|&(strength, _)| strength >= 16)
            .max_by_key(|&(strength, pos)| (strength, -(pos - expected).abs()))
            .map(|(_, pos)| pos as f32)
    };
    let cx = frame.width as f32 * 0.5;
    let cy = h * 0.499;
    let half = pitch * SIDE as f32 * 0.5;
    let left = find_edge(true, cx - half, cy);
    let right = find_edge(true, cx + half, cy);
    let top = find_edge(false, cy - half, cx);
    let bottom = find_edge(false, cy + half, cx);
    // When one edge scrolls behind the tab bar or footer, the opposite pair
    // still measures the side length of this square board.
    let span = match (left.zip(right), top.zip(bottom)) {
        (Some((l, r)), Some((t, b))) if ((r - l) - (b - t)).abs() < h * 0.018 => Some((r - l + b - t) * 0.5),
        (Some((l, r)), None) => Some(r - l),
        (None, Some((t, b))) => Some(b - t),
        _ => None,
    };
    if let Some(span) = span {
        let pitch = span / SIDE as f32;
        if let (Some(left), Some(top)) = (left.or_else(|| right.map(|r| r - span)),
                                          top.or_else(|| bottom.map(|b| b - span))) {
            if (h * 0.028..=h * 0.045).contains(&pitch) {
                if let Some(board) = sample_board(left + pitch * 0.5, top + pitch * 0.5, pitch) {
                    return Some(board);
                }
            }
        }
    }
    if white_frame(x, y, pitch) {
        if let Some(board) = sample_board(x, y, pitch) {
            return Some(board);
        }
    }
    let grid = frame.grid_visible(field, None, |x,y,m| mask.visible(frame,x,y,m))?;
    let range = |count: usize| 3 - SIDE as i32..=count as i32 - 3;
    let mut origins = Vec::new();
    for row in range(grid.rows) {
        for col in range(grid.cols) {
            let (x, y) = grid.point(col, row);
            if white_frame(x, y, grid.pitch) {
                origins.push((col, row));
            }
        }
    }
    compare(&grid, &origins)
}

// The rotation check is independent of gate state. An absent button cannot
// establish that the gate is locked, and a cached parent is for layout only.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PreviewConnection {
    CheckGate,
    CheckParent,
    Unlock,
    CheckButton,
    Attach,
}

impl PreviewConnection {
    pub(super) fn observe(gate: Gate, parent_confirmed: bool, button_visible: bool) -> Self {
        match (gate, parent_confirmed, button_visible) {
            (Gate::Empty | Gate::Unknown, _, _) => Self::CheckGate,
            (_, false, _) => Self::CheckParent,
            (Gate::Inactive, true, _) => Self::Unlock,
            (Gate::Active, true, false) => Self::CheckButton,
            (Gate::Active, true, true) => Self::Attach,
        }
    }
}

// Verify the existing board at the neighboring grid position. A cropped
// parent can also be identified by the gate used to open the picker.
pub(super) fn preview_parent<'a>(
    frame: &Frame<'_>, mask: &PreviewMask, models: &'a [Rotated<'a>], variant: &'a BuildVariant,
    link: &ParagonConnection, alignment: &Alignment, from_source: bool,
) -> Option<(&'a ParagonBoard, Match<'a>)> {
    let field = mask.field;
    let parent = variant.paragon.iter().find(|board| board.id == link.parent)?;
    let [dx, dy] = link.direction;
    let (col, row) = (-dx * SIDE as i32, -dy * SIDE as i32);
    let (x, y) = alignment.point(col, row);
    let pitch = alignment.pitch();
    let grid = Grid {
        x, y, pitch, cols: SIDE, rows: SIDE,
        cells: (0..SIDE * SIDE).map(|i| {
            let (cx, cy) = alignment.point(col + (i % SIDE) as i32, row + (i / SIDE) as i32);
            if !mask.visible(frame, cx, cy, pitch * 0.44) { None } else { frame.cell(cx, cy, pitch, field) }
        }).collect(),
    };
    match match_board(&grid, models, 0, 0) {
        Some(found) if found.board.id == parent.id && found.board.rotation == parent.rotation =>
            Some((parent, Match { x: col, y: row, ..found })),
        None if from_source => {
            let board = models.iter().find(|m| m.id == parent.id && m.rotation == parent.rotation)?;
            Some((parent, Match { x: col, y: row, board, score: 0.0 }))
        }
        _ => None,
    }
}
