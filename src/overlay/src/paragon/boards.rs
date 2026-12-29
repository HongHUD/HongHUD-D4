//! Rotated board definitions, guide topology and observed neighbor connections.
use super::{
    Alignment, BuildData, BuildVariant, ConnectionState, Field, Frame, Gate, Grid, Match,
    PlannedBoard, Rotated, GATE, SIDE, SIDES, START,
};
use crate::build_data::ParagonDefinition;

pub(super) fn rotate(row: usize, col: usize, turns: u8) -> (usize, usize) {
    let last = SIDE - 1;
    match turns % 4 {
        0 => (row, col),
        1 => (col, last - row),
        2 => (last - row, last - col),
        _ => (last - col, row),
    }
}

impl<'a> Rotated<'a> {
    pub(super) fn new(id: &'a str, definition: &ParagonDefinition, rotation: u8) -> Self {
        let mut cells = [0; SIDE * SIDE];
        for (i, &kind) in definition.cells.iter().enumerate() {
            let (row, col) = rotate(i / SIDE, i % SIDE, rotation);
            cells[row * SIDE + col] = kind;
        }
        Self { id, rotation, cells }
    }

    pub(super) fn occupied_rows(&self) -> [u32; SIDE] {
        std::array::from_fn(|y| {
            (0..SIDE).fold(0, |bits, x| {
                bits | (u32::from(self.cells[y * SIDE + x] != 0) << x)
            })
        })
    }

    fn has_gate(&self, side: usize) -> bool {
        let (x, y) = gate_cell(side);
        self.cells[y as usize * SIDE + x as usize] == GATE
    }
}

pub(super) fn gate_cell(side: usize) -> (i32, i32) {
    let middle = SIDE as i32 / 2;
    let [dx, dy] = SIDES[side];
    (middle + dx * middle, middle + dy * middle)
}

pub(super) fn planned_boards<'a>(
    variant: &'a BuildVariant,
    models: &[Rotated<'_>],
) -> Option<Vec<PlannedBoard<'a>>> {
    if !variant.paragon_topology_complete {
        return None;
    }
    let mut plans: Vec<PlannedBoard<'_>> = Vec::new();
    for board in &variant.paragon {
        let model = models.iter().find(|m| m.id == board.id && m.rotation == board.rotation)?;
        if plans.iter().any(|p| p.board.id == board.id) {
            return None;
        }
        let mut neighbors = [None; 4];
        let mut position = None;
        for connection in board.incoming() {
            let side = SIDES.iter().position(|&d| d == connection.direction)?;
            let opposite = (side + 2) % SIDES.len();
            let parent_index = plans.iter().position(|p| p.board.id == connection.parent)?;
            let child_index = plans.len();
            let parent = &mut plans[parent_index];
            let parent_model = models.iter().find(|m| {
                m.id == parent.board.id && m.rotation == parent.board.rotation
            })?;
            if neighbors[opposite].is_some() || parent.neighbors[side].is_some() || !parent_model.has_gate(side) || !model.has_gate(opposite) {
                return None;
            }
            parent.neighbors[side] = Some(child_index);
            neighbors[opposite] = Some(parent_index);
            let [dx, dy] = connection.direction;
            let point = [parent.position[0] + dx, parent.position[1] + dy];
            if position.is_some_and(|p| p != point) {
                return None;
            }
            position = Some(point);
        }
        let position = if let Some(point) = position {
            point
        } else {
            if !plans.is_empty() || !model.cells.contains(&START) {
                return None;
            }
            [0, 0]
        };
        if plans.iter().any(|p| p.position == position) {
            return None;
        }
        plans.push(PlannedBoard { board, position, neighbors });
    }
    Some(plans)
}

pub(super) fn connections_verified(states: &[ConnectionState; 4]) -> bool {
    states.iter().all(|state| matches!(state, ConnectionState::Empty | ConnectionState::Pending(_) | ConnectionState::Linked))
}

pub(super) fn connection_states(
    m: &Match<'_>,
    plan: &PlannedBoard<'_>,
    plans: &[PlannedBoard<'_>],
    matches: &[Match<'_>],
    mut known_neighbor: impl FnMut(usize) -> bool,
    mut gate_at: impl FnMut(i32, i32) -> Gate,
) -> [ConnectionState; 4] {
    use ConnectionState as State;
    let mut states = [State::Empty; 4];
    for (side, [dx, dy]) in SIDES.into_iter().enumerate() {
        if !m.board.has_gate(side) {
            continue;
        }
        let (gx, gy) = gate_cell(side);
        let (x, y) = (m.x + gx, m.y + gy);
        let neighbor = matches.iter().find(|n| {
            n.x == m.x + dx * SIDE as i32 && n.y == m.y + dy * SIDE as i32
        });
        let expected = plan.neighbors[side];
        let expected_board = expected.map(|i| plans[i].board);
        if let (Some(expected), Some(actual)) = (expected_board, neighbor) {
            if actual.board.id != expected.id || actual.board.rotation != expected.rotation {
                states[side] = State::Conflict;
                continue;
            }
        }
        let gate = gate_at(x, y);
        let facing = gate_at(x + dx, y + dy);
        if !matches!(gate, Gate::Active | Gate::Inactive) || facing == Gate::Unknown {
            states[side] = State::Unknown;
            continue;
        }
        states[side] = if let Some(index) = expected {
            let expected = plans[index].board;
            if neighbor.is_none() && facing == Gate::Empty && expected.incoming()
                .any(|link| link.parent == plan.board.id)
            {
                State::Pending(gate == Gate::Active)
            } else if gate == Gate::Active && facing == Gate::Active {
                if neighbor.is_some() || known_neighbor(index) { State::Linked } else { State::Unknown }
            } else if neighbor.is_some()
                && matches!((gate, facing), (Gate::Active, Gate::Inactive) | (Gate::Inactive, Gate::Active))
            {
                // A newly attached pair can show only one red gate rim. The
                // matched board IDs and rotations still locate the guide cells.
                State::Aligned
            } else if facing == Gate::Empty && neighbor.is_some() {
                State::Unknown
            } else {
                State::Conflict
            }
        } else {
            let empty = match facing {
                Gate::Empty => neighbor.is_none_or(|n| !n.board.has_gate((side + 2) % SIDES.len())),
                Gate::Inactive => neighbor.is_some_and(|n| n.board.has_gate((side + 2) % SIDES.len())),
                Gate::Active => gate == Gate::Inactive
                    && neighbor.is_some_and(|n| n.board.has_gate((side + 2) % SIDES.len())),
                Gate::Unknown => false,
            };
            if empty {
                State::Empty
            } else if gate == Gate::Active && facing == Gate::Active {
                State::Conflict
            } else {
                State::Unknown
            }
        };
    }
    states
}

pub(super) fn same_board(m: &Match<'_>, plan: &PlannedBoard<'_>) -> bool {
    m.board.id == plan.board.id && m.board.rotation == plan.board.rotation
}

pub(super) fn complete_connections(
    observed: [ConnectionState; 4],
    verified: Option<[ConnectionState; 4]>,
) -> [ConnectionState; 4] {
    std::array::from_fn(|side| match (observed[side], verified) {
        (ConnectionState::Unknown, Some(previous)) => previous[side],
        (known, _) => known,
    })
}

pub(super) fn observe_connections(
    frame: &Frame<'_>,
    field: Field,
    alignment: &Alignment,
    m: &Match<'_>,
    plan: &PlannedBoard<'_>,
    plans: &[PlannedBoard<'_>],
    matches: &[Match<'_>],
    known_neighbor: impl FnMut(usize) -> bool,
) -> [ConnectionState; 4] {
    connection_states(m, plan, plans, matches, known_neighbor, |x, y| {
        frame.gate(alignment.point(x, y), alignment.pitch(), field)
    })
}

pub(super) fn models_for(build: &BuildData) -> Vec<Rotated<'_>> {
    build.paragon_boards.iter().filter(|(_, board)| board.cells.len() == SIDE * SIDE)
        .flat_map(|(id, board)| (0..4).map(|rotation| Rotated::new(id, board, rotation)))
        .collect()
}

// Each bit is one cell of the rotated guide. All boards vote for the same
// translation, including boards that are only partly inside the viewport.
pub(super) struct Atlas {
    pub(super) boards: Vec<([i32; 2], [u32; SIDE])>,
    pub(super) min: [i32; 2],
    pub(super) max: [i32; 2],
}

impl Atlas {
    pub(super) fn new(plans: &[PlannedBoard<'_>], models: &[Rotated<'_>]) -> Self {
        let boards: Vec<_> = plans
            .iter()
            .map(|plan| {
                // planned_boards has already validated these definitions.
                let model = models
                    .iter()
                    .find(|m| m.id == plan.board.id && m.rotation == plan.board.rotation)
                    .unwrap();
                let rows = model.occupied_rows();
                (plan.position.map(|v| v * SIDE as i32), rows)
            })
            .collect();
        let min =
            std::array::from_fn(|axis| boards.iter().map(|(p, _)| p[axis]).min().unwrap_or(0));
        let max =
            std::array::from_fn(|axis| boards.iter().map(|(p, _)| p[axis]).max().unwrap_or(0));
        Self { boards, min, max }
    }

    pub(super) fn empty_tile(&self, col: i32, row: i32) -> bool {
        self.boards.iter().any(|([left, top], rows)| {
            let (x, y) = (col - left, row - top);
            (0..SIDE as i32).contains(&x)
                && (0..SIDE as i32).contains(&y)
                && rows[y as usize] & (1 << x) == 0
        })
    }

    pub(super) fn origin(&self, grid: &Grid) -> Option<(i32, i32)> {
        let radius = SIDE as i32 - 1;
        let x0 = -radius - self.max[0];
        let y0 = -radius - self.max[1];
        let width = (grid.cols as i32 - self.min[0] - x0) as usize;
        let height = (grid.rows as i32 - self.min[1] - y0) as usize;
        let seen = grid
            .cells
            .iter()
            .flatten()
            .filter(|c| c.presence > 0.12)
            .count();
        if seen < 20 {
            return None;
        }
        let mut votes = vec![(0u32, 0u32); width * height];
        let mut rows = vec![(0u32, 0u32); grid.rows];
        for x in -radius..grid.cols as i32 {
            // Slide one new column into the right edge of the board window.
            let entering = x + radius;
            for (y, (known, occupied)) in rows.iter_mut().enumerate() {
                let cell = (entering < grid.cols as i32)
                    .then(|| grid.cells[y * grid.cols + entering as usize])
                    .flatten();
                *known = (*known >> 1) | (u32::from(cell.is_some()) << radius);
                *occupied = (*occupied >> 1)
                    | (u32::from(cell.is_some_and(|c| c.presence > 0.12)) << radius);
            }
            for (pos, template) in &self.boards {
                for y in -radius..grid.rows as i32 {
                    let begin = (-y).max(0) as usize;
                    let end = (grid.rows as i32 - y).min(SIDE as i32) as usize;
                    let mut hits = 0;
                    let mut expected = 0;
                    for (i, bits) in template[begin..end].iter().enumerate() {
                        let (known, occupied) = rows[(y + (begin + i) as i32) as usize];
                        hits += (bits & occupied).count_ones();
                        expected += (bits & known).count_ones();
                    }
                    let v =
                        &mut votes[(y - pos[1] - y0) as usize * width + (x - pos[0] - x0) as usize];
                    v.0 += hits;
                    v.1 += expected;
                }
            }
        }
        let (mut best, mut rival, mut index) = (0.0f32, 0.0f32, 0);
        for (i, (hits, expected)) in votes.into_iter().enumerate() {
            if hits < 18 {
                continue;
            }
            let score = 2.0 * hits as f32 / (expected as usize + seen) as f32;
            if score > best {
                rival = best;
                (best, index) = (score, i);
            } else {
                rival = rival.max(score);
            }
        }
        (best >= 0.65 && best - rival >= 0.055)
            .then_some((x0 + (index % width) as i32, y0 + (index / width) as i32))
    }
}
