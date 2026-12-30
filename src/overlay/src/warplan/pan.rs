//! Register a translated controller tree from visible passive rims. The
//! randomized route on the left never enters the correspondence search.
use super::{AnchorSearch, Mouse, WarplanBranch};

pub(crate) const ANCHOR_RAYS: [(i32, i32, i32, i32); 16] = [
    (21, 0, 23, 0),
    (-21, 0, -23, 0),
    (0, 21, 0, 23),
    (0, -21, 0, -23),
    (15, 15, 16, 16),
    (-15, -15, -16, -16),
    (15, -15, 16, -16),
    (-15, 15, -16, 16),
    (19, 8, 21, 9),
    (-19, -8, -21, -9),
    (19, -8, 21, -9),
    (-19, 8, -21, 9),
    (8, 19, 9, 21),
    (-8, -19, -9, -21),
    (8, -19, 9, -21),
    (-8, 19, -9, 21),
];

impl Mouse<'_> {
    // Search in the same right-relative units as center() and rim_at().
    // Test opposite sides first to discard flat background early.
    pub(super) fn anchors(&self, gain: i32) -> Vec<(i32, i32)> {
        let mut candidates = Vec::new();
        // Map each axis once per frame instead of dividing for every ray.
        let xs: [i32; 704] = std::array::from_fn(|i| self.pos(1340 + i as i32, 0).0);
        let ys: [i32; 680] = std::array::from_fn(|i| self.pos(0, 275 + i as i32).1);
        let light = |x: i32, y: i32| self.0.light(xs[(x - 1340) as usize], ys[(y - 275) as usize]);
        // Stagger adjacent lines so an odd-pixel pan cannot put the entire
        // regular grid of nodes between samples.
        for y in 300..927 {
            for x in (1365 + y % 3..2019).step_by(3) {
                let mut votes = 0;
                let mut strength = 0;
                for (i, (a, b, c, d)) in ANCHOR_RAYS.iter().enumerate() {
                    let contrast = (light(x + c, y + d) - light(x + a, y + b)) * gain;
                    votes += i32::from(contrast >= 12);
                    strength += contrast.clamp(-35, 35);
                    if (i == 3 && votes < 2) || (i == 7 && votes < 4) {
                        break;
                    }
                }
                if votes >= 10 && strength >= 190 {
                    candidates.push((strength, x, y));
                }
            }
        }
        rank_anchors(candidates)
    }
}

pub(crate) fn rank_anchors(mut candidates: Vec<(i32, i32, i32)>) -> Vec<(i32, i32)> {
    candidates.sort_unstable_by(|a, b| b.cmp(a));
    let mut centers = Vec::new();
    for (_, x, y) in candidates {
        if centers
            .iter()
            .all(|&(u, v)| x.abs_diff(u) > 8 || y.abs_diff(v) > 8)
        {
            centers.push((x, y));
            if centers.len() == 64 {
                break;
            }
        }
    }
    centers
}

impl Mouse<'_> {
    // The controller initially centers the root, including when the route
    // on the left has focus. Repeated rows of passive discs can otherwise
    // tie or favor a different row. A white diamond must cross all four
    // quadrants and have dark rails on both sides, not just a bright icon.
    pub(super) fn centered_focus(&self) -> bool {
        [38, 46].into_iter().any(|distance| {
            [(1, 1), (-1, 1), (-1, -1), (1, -1)].into_iter().all(|(sx, sy)| {
                [5, 8, 11, 14, distance - 14, distance - 11, distance - 8, distance - 5]
                    .into_iter()
                    .filter(|&u| {
                        let light = |r| self.gray(1671 + sx * u, 558 + sy * (r - u));
                        let middle = light(distance).max(light(distance - 1)).max(light(distance + 1));
                        middle >= 80 && middle > 38 + light(distance - 9).max(light(distance + 9))
                    })
                    .count() >= 5
            })
        })
    }

    // The same white focus border can also enclose an ordinary node, or
    // the gap between nodes mid-pan. Only a matching client root sprite
    // can disambiguate the geometry of a translated, repeating grid.
    fn root_art(&self, branch: &WarplanBranch) -> bool {
        use crate::{paragon::Frame, scene_symbols::Symbol, ui_layout::Anchor};
        use std::{collections::HashMap, sync::{LazyLock, OnceLock}};
        // Key the cache by the installed catalog. An invalid import must
        // neither populate a slot nor poison a later, correct selection.
        type Entry = (u32, OnceLock<Option<Symbol>>);
        static ROOTS: LazyLock<HashMap<String, Entry>> = LazyLock::new(|| {
            let ids: HashMap<String, u32> = serde_json::from_str(
                include_str!("../../../../data/scene-war-roots.json"),
            ).expect("scene war plan roots");
            ids.into_iter().map(|(key,id)| (key, (id, OnceLock::new()))).collect()
        });
        let Some((id, cache)) = ROOTS.get(&branch.key) else { return false; };
        if *id != branch.root_icon { return false; }
        let Some(icon) = cache.get_or_init(|| Symbol::filtered(&format!("war-{id}"), 0.43, 35, 94))
            else { return false; };
        let frame = Frame { pixels: self.0.pixels, width: self.0.width as usize, height: self.0.height as usize };
        let x = if self.0.sidebar { 2096. } else { 2090. };
        icon.score(&frame, Anchor::Right, x, 698., 117.) >= 0.62
    }

    #[cfg(test)]
    pub(super) fn panned_nodes(&self, branch: &WarplanBranch) -> Option<Vec<(u32, i32, i32)>> {
        self.panned_nodes_with_gpu(branch, &mut AnchorSearch::new(None))
    }

    pub(super) fn panned_nodes_with_gpu(
        &self,
        branch: &WarplanBranch,
        search: &mut AnchorSearch<'_>,
    ) -> Option<Vec<(u32, i32, i32)>> {
        let gain = if self.dimmed() { 2 } else { 1 };
        if self.centered_focus() && self.root_art(branch) {
            let root = branch.nodes.iter().find(|n| n.kind == "root")?;
            let (x, y) = Self::center(root)?;
            return self.project_visible(branch, 1671 - x, 558 - y, gain);
        }
        search.requested = true;
        let cpu;
        let size = (self.0.width as usize, self.0.height as usize);
        let anchors = if let Some(centers) = search.gpu.and_then(|g| g.anchors(size, self.0.sidebar, gain)) {
            crate::telemetry::count("gpu_warplan_used");
            centers
        } else {
            cpu = self.anchors(gain);
            &cpu
        };
        let nodes: Vec<_> = branch
            .nodes
            .iter()
            .filter(|n| matches!(n.kind.as_str(), "passive" | "choice"))
            .filter_map(|n| Some((n, Self::center(n)?)))
            .collect();
        // Each observed disc votes once for each possible translation.
        // Group near-identical translations without quantizing across bin edges.
        let mut votes = Vec::new();
        for &(x, y) in anchors {
            for &(node, (u, v)) in &nodes {
                if node.kind == "passive" {
                    votes.push((x - u, y - v));
                }
            }
        }
        votes.sort_unstable();
        let mut poses = Vec::new();
        let mut start = 0;
        for &(x, y) in &votes {
            while votes[start].0 < x - 4 {
                start += 1;
            }
            let mut count = 0;
            let mut sum = (0, 0);
            for &(u, v) in &votes[start..] {
                if u > x + 4 {
                    break;
                }
                if y.abs_diff(v) <= 4 {
                    count += 1;
                    sum.0 += u;
                    sum.1 += v;
                }
            }
            // Three seeds only nominate a fit for independent circle,
            // diamond and adjacency checks below. They cannot authorize it.
            if count >= 3 {
                poses.push((
                    count,
                    (sum.0 as f32 / count as f32).round() as i32,
                    (sum.1 as f32 / count as f32).round() as i32,
                ));
            }
        }
        let (count, dx, dy) = *poses.iter().max()?;
        if poses
            .iter()
            .any(|&(n, x, y)| n >= count && (dx.abs_diff(x) > 6 || dy.abs_diff(y) > 6))
        {
            return None;
        }
        let hits = self.project_visible(branch, dx, dy, gain)?;
        if count < 4 {
            // A different page can have an identical row of discs. In the
            // absence of a fourth coarse vote, require a fourth measured
            // circle and two different choices joined to measured circles
            // by the current branch. Focus position is not an anchor.
            let visible = |id| hits.iter().any(|&(n, _, _)| n == id);
            let is_disc = |id| nodes.iter().any(|(n, _)| n.id == id && n.kind == "passive");
            let circles = hits.iter().filter(|(id, _, _)| is_disc(*id)).count();
            let linked_choices = hits.iter().filter(|(id, _, _)| {
                !is_disc(*id) && branch.edges.iter().any(|&[a,b]| {
                    (a == *id && visible(b) && is_disc(b)) || (b == *id && visible(a) && is_disc(a))
                })
            }).count();
            if circles < 4 || linked_choices < 2 {
                return None;
            }
        }
        Some(hits)
    }

    fn project_visible(&self, branch: &WarplanBranch, dx: i32, dy: i32, gain: i32) -> Option<Vec<(u32, i32, i32)>> {
        let nodes = branch.nodes.iter()
            .filter(|n| matches!(n.kind.as_str(), "passive" | "choice"))
            .filter_map(|n| Some((n, Self::center(n)?)));
        // A projection is never a mark. Recheck the complete rim at the
        // fitted position, including choices that did not vote for the pose.
        let mut hits = Vec::new();
        for (node, (x, y)) in nodes {
            let (x, y) = (x + dx, y + dy);
            if !(1365..=2018).contains(&x) || !(300..=926).contains(&y) {
                continue;
            }
            if let Some(rim) = self.rim_at(x, y, node.kind == "choice", 3, gain) {
                // Asymmetric lighting can pull the strongest edge to one
                // side. Limit its correction of the multi-node fit.
                let (x, y) = if node.kind == "choice" {
                    // Diamond tips are asymmetric when a choice is active.
                    self.pos(x, y)
                } else {
                    self.pos(rim.x.clamp(x - 1, x + 1), rim.y.clamp(y - 1, y + 1))
                };
                hits.push((node.id, x, y));
            }
        }
        (hits.len() >= 4).then_some(hits)
    }
}
