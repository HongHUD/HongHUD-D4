//! Match the observed node pattern before considering the guide's topology.
//! Each binary template includes every non-empty cell of one rotated client board.
use super::{Field, Frame, Grid, Match, Rotated, SIDE};

const MIN_HITS: u32 = 12;
const MIN_SCORE: f32 = 0.75;
const MARGIN: f32 = 0.05;
const SPAN: i32 = SIDE as i32;

#[derive(Default, Clone, Copy)]
struct Row {
    visible: u32,
    points: u32,
}

// The strongest patch must establish a single origin modulo the board size.
// Separate boards on the same lattice support one another and are not rivals.
struct Candidate<'a> {
    found: Match<'a>,
    support: f32,
    lead: f32,
}

fn same_phase(a: &Match<'_>, b: &Match<'_>) -> bool {
    (a.x - b.x) % SPAN == 0 && (a.y - b.y) % SPAN == 0
}

impl Grid {
    // Use the phase already measured from the frame. A high-contrast centre
    // alone can be text or terrain. Require the surrounding node rim as well.
    // No global background luminance cutoff is used for point membership.
    pub(super) fn point_matches<'a>(
        &self,
        frame: &Frame<'_>,
        field: Field,
        models: &'a [Rotated<'a>],
        phase: Option<(i32, i32)>,
        point: impl Fn(i32, i32) -> (f32, f32),
    ) -> Vec<Match<'a>> {
        let mut samples = vec![0u8; self.cells.len()];
        for (index, cell) in self.cells.iter().enumerate() {
            let Some(cell) = cell else { continue };
            let (x, y) = point((index % self.cols) as i32, (index / self.cols) as i32);
            samples[index] =
                if cell.contrast > 32. && frame.shows_rim(x, y, self.pitch, false, field) {
                    3
                } else {
                    1
                };
        }
        let templates: Vec<_> = models.iter().map(Rotated::occupied_rows).collect();
        let mut candidates = vec![];
        let mut rows = vec![Row::default(); self.rows];
        // Each horizontal step introduces only one new column. Unknown cells
        // outside the viewport count neither as misses nor as negative points.
        for x in 1 - SPAN..self.cols as i32 {
            let entering = (x + SPAN - 1) as usize;
            for (i, row) in rows.iter_mut().enumerate() {
                let value = if entering < self.cols {
                    samples[i * self.cols + entering]
                } else {
                    0
                };
                row.visible = (row.visible >> 1) | (u32::from(value & 1) << (SIDE - 1));
                row.points = (row.points >> 1) | (u32::from(value >> 1) << (SIDE - 1));
            }
            if phase.is_some_and(|(sx, _)| (x - sx) % SPAN != 0) {
                continue;
            }
            for y in 1 - SPAN..self.rows as i32 {
                if phase.is_some_and(|(_, sy)| (y - sy) % SPAN != 0) {
                    continue;
                }
                let top = (-y).max(0) as usize;
                let bottom = (self.rows as i32 - y).min(SPAN) as usize;
                let visible = &rows[y.max(0) as usize..(y + bottom as i32) as usize];
                let seen: u32 = visible.iter().map(|r| r.points.count_ones()).sum();
                if seen < MIN_HITS {
                    continue;
                }
                let mut best = 0.;
                let mut second = 0.;
                let mut winner = None;
                for (board, template) in models.iter().zip(&templates) {
                    let (mut hits, mut expected) = (0, 0);
                    for (row, &bits) in visible.iter().zip(&template[top..bottom]) {
                        hits += (row.points & bits).count_ones();
                        expected += (row.visible & bits).count_ones();
                    }
                    // The small support penalty discounts fragments of a larger board.
                    let score = (2 * hits) as f32 / (expected + seen + 5) as f32;
                    if score > best {
                        second = best;
                        best = score;
                        let support = (2 * hits) as f32 - MIN_SCORE * (expected + seen) as f32;
                        winner = Some((Match { x, y, board, score }, support, hits));
                    } else if score > second {
                        second = score;
                    }
                }
                if let Some((found, support, hits)) = winner {
                    if hits >= MIN_HITS && best >= MIN_SCORE {
                        candidates.push(Candidate {
                            found,
                            support,
                            lead: best - second,
                        });
                    }
                }
            }
        }
        candidates.sort_unstable_by(|a, b| b.support.total_cmp(&a.support));
        let Some(first) = candidates.first() else {
            return vec![];
        };
        if candidates.iter().any(|other| {
            !same_phase(&first.found, &other.found) && other.support >= first.support * 0.85
        }) {
            return vec![];
        }
        let (sx, sy) = (first.found.x, first.found.y);
        candidates.retain(|c| {
            (c.found.x - sx) % SPAN == 0 && (c.found.y - sy) % SPAN == 0 && c.lead >= MARGIN
        });
        // A board can be placed just once. Don't choose between conflicting copies.
        let mut matches: Vec<_> = candidates.into_iter().map(|c| c.found).collect();
        let mut ids = std::collections::HashMap::new();
        for m in &matches {
            *ids.entry(m.board.id).or_insert(0) += 1;
        }
        matches.retain(|m| ids[m.board.id] == 1);
        matches
    }
}
