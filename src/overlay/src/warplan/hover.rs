//! A panned tree may leave enough of a ring visible to match even when
//! the foreground tooltip cuts across the circle or the requested rank.
use super::{Mouse, Panel, WarplanBranch, WarplanMark};
use crate::{
    paragon::Frame,
    scene_symbols::Symbol,
    ui_layout::{correlation, Anchor},
};

const STATUS: &[u8; 2 * 48 * 12] = include_bytes!("../../../../data/scene-warplan-status.bin");

#[derive(Clone, Copy, Debug)]
pub(super) enum Status {
    NotLearned,
    CannotLearn,
}

impl Status {
    pub(super) fn reconcile(self, current: Option<u32>) -> (Option<u32>, Option<bool>) {
        match (self, current) {
            // A contradictory rank stays unknown. "Not learned" never
            // certifies that the node is available or locked.
            (Self::NotLearned, None | Some(0)) => (Some(0), None),
            (Self::NotLearned, Some(_)) => (None, None),
            // A lock is not a zero. Do not override a lit path or a badge.
            (Self::CannotLearn, Some(n)) if n > 0 => (current, None),
            (Self::CannotLearn, _) => (current, Some(true)),
        }
    }
}

#[test]
fn instruction_and_observed_rank_are_independent() {
    use Status::*;
    assert_eq!(NotLearned.reconcile(None), (Some(0), None));
    assert_eq!(NotLearned.reconcile(Some(1)), (None, None));
    assert_eq!(CannotLearn.reconcile(None), (None, Some(true)));
    assert_eq!(CannotLearn.reconcile(Some(0)), (Some(0), Some(true)));
    assert_eq!(CannotLearn.reconcile(Some(1)), (Some(1), None));
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Tooltip {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Tooltip {
    // Compare the complete localized label on this card. The measured
    // stroke extent, not a preset baseline, determines the sample grid.
    fn instruction(&self, p: &Panel<'_>) -> Option<Status> {
        let red = |x, y| {
            let [r, g, b] = p.color(x, y);
            (r - g.max(b)).max(0) as u8
        };
        let x0 = self.right - p.px(158);
        let x1 = self.right - p.px(15);
        let y0 = self.top + p.px(80);
        let y1 = self.bottom - p.px(10);
        let (mut l, mut r, mut t, mut b) = (x1, x0, y1, y0);
        for y in y0..y1 {
            for x in x0..x1 {
                if red(x, y) >= 60 {
                    l = l.min(x);
                    r = r.max(x);
                    t = t.min(y);
                    b = b.max(y);
                }
            }
        }
        let (w, h) = (r + 1 - l, b + 1 - t);
        if !(p.px(86)..=p.px(110)).contains(&w) || !(p.px(18)..=p.px(27)).contains(&h) {
            return None;
        }
        let mut scores = [0f32; 2];
        for dx in -1..=1 {
            for dy in -1..=1 {
                let samples: [u8; 48 * 12] = std::array::from_fn(|i| {
                    let x = l - 1 + dx + (2 * (i % 48) as i32 + 1) * (w + 2) / 96;
                    let y = t - 1 + dy + (2 * (i / 48) as i32 + 1) * (h + 2) / 24;
                    red(x, y)
                });
                for (value, mask) in scores.iter_mut().zip(STATUS.chunks_exact(48 * 12)) {
                    let score = correlation(mask, &samples).unwrap_or(0.);
                    if score <= *value {
                        continue;
                    }
                    let intact = (0..4).all(|j| {
                        let cell = |image: &[u8]| -> [u8; 144] {
                            std::array::from_fn(|i| image[i / 12 * 48 + j * 12 + i % 12])
                        };
                        correlation(&cell(mask), &cell(&samples)).is_some_and(|s| s >= 0.4)
                    });
                    if intact {
                        *value = score;
                    }
                }
            }
        }
        match scores {
            [a, b] if a >= 0.58 && a - b > 0.14 => Some(Status::NotLearned),
            [a, b] if b >= 0.58 && b - a > 0.14 => Some(Status::CannotLearn),
            _ => None,
        }
    }

    pub(super) fn focused(
        &self,
        mouse: &Mouse<'_>,
        branch: &WarplanBranch,
        nodes: &[(u32, i32, i32)],
    ) -> Option<(u32, Status)> {
        let p = mouse.0;
        if !mouse.centered_focus() {
            return None;
        }
        let (cx, cy) = mouse.pos(1671, 558);
        let mut focus = nodes
            .iter()
            .filter(|&&(_, x, y)| (cx - x).abs().max((cy - y).abs()) <= p.px(8));
        let &(id, x, y) = focus.next()?;
        if focus.next().is_some() {
            return None;
        }
        let icon = branch.nodes.iter().find(|n| n.id == id)?.icon?;
        if branch.nodes.iter().filter(|n| n.icon == Some(icon)).count() != 1 {
            return None;
        }
        let state = self.instruction(p)?;
        let f = Frame {
            pixels: p.pixels,
            width: p.width as _,
            height: p.height as _,
        };
        let (s, left) = Anchor::Right.mapping(p.width, p.height);
        let matches = |art: &Symbol, u: i32, v: i32, side: f32| {
            let (u, v) = ((u as f32 - left) / s, v as f32 / s);
            [1., 0.94, 1.06].into_iter().any(|step| {
                [0., -2., 2.]
                    .into_iter()
                    .any(|dy| art.score(&f, Anchor::Right, u, v + dy, side * step) >= 0.68)
            })
        };
        // Cache only one immutable client template, never a node, a guide
        // or a previous frame's score. Recheck both images on every read.
        thread_local! {
            static LAST_ART: std::cell::RefCell<Option<(u32, Symbol)>> = const { std::cell::RefCell::new(None) };
        }
        LAST_ART.with_borrow_mut(|slot| {
            if slot.as_ref().is_none_or(|(key, _)| *key != icon) {
                *slot = Some((icon, Symbol::new(&format!("war-{icon}"), 0.70, 20)?));
            }
            let art = &slot.as_ref()?.1;
            (matches(art, x, y, 54.) && matches(art, (self.left + self.right) / 2, self.top, 92.))
                .then_some((id, state))
        })
    }

    #[cfg(test)]
    pub(super) fn bounds(&self) -> [i32; 4] {
        [self.left, self.top, self.right, self.bottom]
    }

    pub(super) fn intersects(&self, mark: &WarplanMark, height: i32) -> bool {
        let px = (height / 80).clamp(11, 24) as f32;
        let w = ((mark.badge().chars().count() as f32 * 0.78 + 0.85) * px * 0.5).ceil() as i32;
        let r = mark.radius + (mark.radius as f32 / 24.).ceil() as i32;
        let half = r.max(w);
        mark.x + half > self.left
            && mark.x - half < self.right
            && mark.y + r > self.top
            && mark.y - mark.radius - ((px * 1.25).ceil() as i32) < self.bottom
    }
}

impl Panel<'_> {
    pub(super) fn panned_tooltip(&self) -> Option<Tooltip> {
        // Right-hand tree. Search for both engraved vertical rails across
        // the same rows, then measure the actual horizontal lips. A single
        // straight line or the white focus diamond cannot supply a mask.
        let step = (self.height / 160).max(2);
        let depth = (self.height / 196).max(2);
        let edge = |x, y, dx, dy| {
            let [r, g, b] = self.color(x, y);
            g >= 42
                && g >= r + 2
                && g.abs_diff(b) < 20
                && g - self.color(x + dx * depth, y + dy * depth)[1] >= 18
        };
        let vertical = |x, y, dir| {
            edge(x, y, dir, 0) && (-3..=3).filter(|d| edge(x, y + d * step, dir, 0)).count() >= 5
        };
        for y in (self.px(275)..self.px(1260)).step_by((step * 5) as usize) {
            for right in (self.right(1570).max(0)..self.width - 1).step_by(2) {
                if !vertical(right, y, -1) {
                    continue;
                }
                for left in (right - self.height * 43 / 100).max(0)..right - self.height * 35 / 100
                {
                    if !vertical(left, y, 1) {
                        continue;
                    }
                    let width = right - left;
                    let lip = |dir: i32| {
                        let mut end = y;
                        let mut v = y;
                        while v > step
                            && v < self.height - step
                            && v.abs_diff(end) <= (3 * step) as u32
                        {
                            if [(left, 1), (right, -1)]
                                .iter()
                                .all(|&(x, d)| (-1..=1).any(|j| edge(x + j, v, d, 0)))
                            {
                                end = v;
                            }
                            v += dir * step;
                        }
                        (-3 * step..=3 * step)
                            .rev()
                            .map(|i| end + dir * i)
                            .find(|&v| {
                                (1..=20)
                                    .filter(|j| edge(left + j * width / 21, v, 0, -dir))
                                    .count()
                                    >= 11
                            })
                    };
                    let (Some(top), Some(bottom)) = (lip(-1), lip(1)) else {
                        continue;
                    };
                    if bottom - top >= self.height / 10 && top < y && y < bottom {
                        return Some(Tooltip {
                            left,
                            top,
                            right,
                            bottom,
                        });
                    }
                }
            }
        }
        None
    }
}
