//! Project selected guide cells into a measured board pose with current evidence.
use super::{
    boards::same_board, gate_cell, rotate, Alignment, BuildData, ConnectionState, Field, Frame,
    GlyphSocket, Mark, MarkKind, Match, ParagonBoard, ParagonView, PlannedBoard, Portal, Rotated,
    GATE, SIDE, SIDES, SOCKET,
};

impl ParagonView {
    // Only a separately verified map position can identify the requested
    // replacement. Without it we can still read this board's own orientation.
    pub(super) fn record_matches(
        &mut self,
        build: &BuildData,
        plans: &[PlannedBoard<'_>],
        alignment: &Alignment,
        matches: &[Match<'_>],
        located: bool,
    ) {
        for m in matches {
            if matches.iter().filter(|other| other.board.id == m.board.id).count() != 1 {
                continue;
            }
            let listed = plans.iter().find(|p| p.board.id == m.board.id);
            let target = if located {
                plans.iter().find(|p| p.position.map(|v| v * SIDE as i32) == [m.x, m.y])
            } else {
                listed
            };
            self.record_board(build, m, alignment, target.map(|p| p.board), listed.is_some());
            if let Some(plan) = target.filter(|plan| !same_board(m, plan)) {
                self.instruction.get_or_insert_with(|| correction(build, plan, m.board));
            }
        }
    }
}

pub(super) fn rotation_hint(name: &str, turns: u8) -> String {
    debug_assert!((1..=3).contains(&turns));
    format!("「{name}」顺时针旋转 {turns} 次")
}

fn correction(build: &BuildData, plan: &PlannedBoard<'_>, actual: &Rotated<'_>) -> String {
    let target = plan.board;
    let name = &build.paragon_boards[&target.id].name;
    if target.id != actual.id {
        format!("攻略要求：{name}")
    } else {
        rotation_hint(name, (target.rotation + 4 - actual.rotation) % 4)
    }
}

pub(super) fn draw_board(
    frame: &Frame<'_>,
    field: Field,
    build: &BuildData,
    plans: &[PlannedBoard<'_>],
    plan: &PlannedBoard<'_>,
    m: &Match<'_>,
    alignment: &Alignment,
    observed: &[ConnectionState; 4],
    result: &mut ParagonView,
) {
    let pitch = alignment.pitch();
    result.reserve_board(m, alignment);
    draw_selected(frame, field, plan.board, m, alignment, &mut result.marks, Placement::Attached,
        |x, y, kind| frame.shows_rim(x, y, pitch, kind == MarkKind::Gate, field), |c, r, x, y| {
        let (side, active, next) = observed.iter().enumerate().find_map(|(side, state)| {
            let ConnectionState::Pending(active) = state else { return None };
            if gate_cell(side) != (c, r) { return None; }
            Some((side, *active, plans[plan.neighbors[side]?].board))
        })?;
        let [dx, dy] = SIDES[side];
        let facing = alignment.point(m.x + c + dx, m.y + r + dy);
        result.portals.push(Portal { target: next.id.clone(), side, x, y, pitch, facing });
        let name = &build.paragon_boards[&next.id].name;
        // Keep the cue on its gate so it disappears with the mark. Multiple
        // exits never compete for the HUD or replace a positioning hint.
        let status = if active { "可接入" } else { "待解锁" };
        Some(format!("{status}·{name}"))
    });
}

#[derive(Clone, Copy)]
pub(super) enum Placement {
    Attached,
    Preview,
}

pub(super) fn draw_selected(
    frame: &Frame<'_>, field: Field, board: &ParagonBoard, m: &Match<'_>,
    alignment: &Alignment, marks: &mut Vec<Mark>, placement: Placement,
    visible: impl Fn(f32, f32, MarkKind) -> bool,
    mut gate_label: impl FnMut(i32, i32, f32, f32) -> Option<String>,
) {
    let pitch = alignment.pitch();
    for cell in &board.selected {
        if cell.iter().any(|&v| v as usize >= SIDE) {
            continue;
        }
        let (r, c) = rotate(cell[0] as usize, cell[1] as usize, board.rotation);
        let (x, y) = alignment.point(m.x + c as i32, m.y + r as i32);
        if !field.covers(x, y, frame) {
            continue;
        }
        let kind = match m.board.cells[r * SIDE + c] {
            GATE => MarkKind::Gate,
            SOCKET => MarkKind::Glyph,
            _ => MarkKind::Node,
        };
        // gate_label also records where the picker was opened. Never publish
        // an invisible gate as a possible source.
        if !visible(x, y, kind) {
            continue;
        }
        let label = match kind {
            MarkKind::Gate => gate_label(c as i32, r as i32, x, y),
            MarkKind::Glyph => board.glyphs.iter().find(|glyph| glyph.cell == *cell)
                .map(|glyph| glyph.name.clone()),
            MarkKind::Node => None,
        };
        if kind == MarkKind::Glyph && label.as_ref().is_none_or(|name| name.trim().is_empty()) {
            continue;
        }
        let socket = (kind == MarkKind::Glyph).then(|| GlyphSocket { board: board.id.clone(), cell: *cell });
        let active = match (placement, kind) {
            // The picker shows a planned route, with no observed allocation.
            // The attached parent still has its own observed state.
            (Placement::Preview, _) => None,
            (_, MarkKind::Gate) => frame.gate((x, y), pitch, field).active(),
            _ => frame.allocated(x, y, pitch, field),
        };
        marks.push(Mark { x: x + 0.5, y: y + 0.5, pitch, kind, label, active, socket, glyph_matched: false });
    }
}
