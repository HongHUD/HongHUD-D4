//! Locate fixed-layout mouse nodes and reconcile their current path and tooltip evidence.
use super::{differences, Mouse, Rim, WarplanBranch, WarplanMark, WarplanView};

impl Mouse<'_> {
    pub(super) fn center(node: &crate::build_data::WarplanNode) -> Option<(i32, i32)> {
        let x = 1671.0 + node.x * 0.1;
        let y = 557.0 + node.y * 0.1875;
        ((1340.0..=2000.0).contains(&x) && (306.0..=923.0).contains(&y))
            .then_some((x.round() as i32, y.round() as i32))
    }

    pub(super) fn rim(&self, node: &crate::build_data::WarplanNode) -> Option<Rim> {
        let (x, y) = Self::center(node)?;
        self.rim_at(x, y, node.kind == "choice", 2, 1)
    }

    pub(super) fn rim_at(&self, x: i32, y: i32, choice: bool, tolerance: i32, gain: i32) -> Option<Rim> {
        // Inner dark line and raised edge sampled on a circle (ordinary)
        // or diamond (mutually exclusive choice). Color alone is insufficient.
        let radial = if choice {
            [
                (18, 0, 24, 0, 27, 0),
                (13, 5, 17, 7, 19, 8),
                (9, 9, 12, 12, 14, 14),
                (5, 13, 7, 17, 8, 19),
            ]
        } else {
            [
                (21, 0, 23, 0, 26, 0),
                (19, 8, 21, 9, 24, 10),
                (15, 15, 16, 16, 18, 18),
                (8, 19, 9, 21, 10, 24),
            ]
        };
        let mut best = Rim::default();
        for dx in -tolerance..=tolerance {
            for dy in -tolerance..=tolerance {
                let mut rim = Rim {
                    x: x + dx,
                    y: y + dy,
                    ..Default::default()
                };
                let mut votes = 0;
                for rot in 0..4 {
                    let pos = |a: i32, b: i32| {
                        let (u, v) = match rot {
                            0 => (a, b),
                            1 => (-b, a),
                            2 => (-a, -b),
                            _ => (b, -a),
                        };
                        (x + dx + u, y + dy + v)
                    };
                    for (a, b, c, d, e, f) in radial {
                        let (u, v) = pos(a, b);
                        let (m, n) = pos(c, d);
                        let contrast = (self.gray(m, n) - self.gray(u, v)) * gain;
                        votes += i32::from(contrast >= 12);
                        rim.strength += contrast.clamp(-35, 35);
                        let (u, v) = pos(e, f);
                        let [r, g, b] = self.rgb(u, v);
                        rim.red += i32::from(r > g.max(b) + 35);
                        rim.blue += i32::from(b > r + 14 && b > 38);
                        rim.white += i32::from(r.min(b).min(g) > 122);
                    }
                }
                if choice && rim.red >= 10 {
                    rim.strength += rim.red * 24;
                }
                if (votes >= 9 || (choice && rim.red >= 10)) && rim.strength > best.strength {
                    best = rim;
                }
            }
        }
        (best.strength >= 190).then_some(best)
    }

    pub(super) fn active_path(&self, branch: &WarplanBranch, id: u32, rim: Rim) -> bool {
        // A red icon can be unselected. Only accept an active rim AND a
        // lit connection to an actual neighbor for a single-rank node.
        if rim.red < 10 {
            return false;
        }
        let Some((origin_x, origin_y)) = branch.nodes.iter().find(|n| n.id == id).and_then(Self::center) else {
            return false;
        };
        branch.edges.iter().any(|&[a, b]| {
            let other = if a == id {
                b
            } else if b == id {
                a
            } else {
                return false;
            };
            let Some((x, y)) = branch.nodes.iter().find(|n| n.id == other).and_then(Self::center) else {
                return false;
            };
            let (x, y) = (x + rim.x - origin_x, y + rim.y - origin_y);
            if !(1320..2048).contains(&x) || !(262..966).contains(&y) { return false; }
            // On short links the tips of the two raised frames reach the
            // outer 40% of the span. Verify three points in the open gap.
            [9, 10, 11].iter().all(|&s| {
                let u = (s * x + (20 - s) * rim.x) / 20;
                let v = (s * y + (20 - s) * rim.y) / 20;
                (-2..=2).any(|d| self.red(u + d, v) > 30 || self.red(u, v + d) > 30)
            })
        })
    }

    fn tooltip(&self, rim: Rim) -> (Option<u32>, Option<bool>) {
        // The anchored tooltip can explicitly say "无法习得" or "尚未学习".
        // Neither a dim icon nor zero spendable points establishes a lock.
        // Inspect both glyph rasters. No height implies a cursor, lock or rank.
        let first = self.tooltip_raster(rim, false);
        let second = self.tooltip_raster(rim, true);
        match (first,second) {
            ((None,None),b) => b,
            (a,(None,None)) => a,
            (a,b) if a==b => a,
            _ => (None,None),
        }
    }

    fn tooltip_raster(&self,rim:Rim,native:bool)->(Option<u32>,Option<bool>){
        // WGC excludes the cursor. In that capture the red cross itself
        // and the bright hover circle are visible instead of a blue glow.
        let cross = native
            && [(-6, -5), (-5, 7), (6, -4), (6, 8)]
                .into_iter()
                .filter(|(u, v)| self.red(rim.x + u, rim.y + v) > 105)
                .count()
                >= 3;
        if rim.blue >= 7 || (native && (rim.white > 0 || cross)) {
            for (dx, dy, stamp, locked) in [
                (
                    -184,
                    329,
                    if native {
                        [
                            0x7c000200, 0x087e00fc, 0x08440010, 0x0050f8fe, 0xfa400000, 0xf84c5088,
                            0x5040fae4, 0x20208262,
                        ]
                    } else {
                        [
                            0x38000000, 0x7a007818, 0x40003010, 0x7800787e, 0x02001418, 0x7a4c4408,
                            0x006078e4, 0x00000000,
                        ]
                    },
                    true,
                ),
                (
                    -177,
                    -212,
                    if native {
                        [
                            0x00000000, 0x3f200050, 0x0001007e, 0x083c0042, 0x0010187a, 0x067f2462,
                            0x00004342, 0x300c0062,
                        ]
                    } else {
                        [
                            0x00000000, 0x0c2a0842, 0x0041087e, 0x08383f42, 0x00103c5e, 0x06182c16,
                            0x00080942, 0x300c0860,
                        ]
                    },
                    false,
                ),
            ] {
                if native && locked && !cross {
                    continue;
                }
                let x0 = rim.x + dx;
                let y0 = rim.y + dy;
                if !(0..84)
                    .step_by(4)
                    .any(|x| (0..21).step_by(4).any(|y| self.red(x0 + x, y0 + y) > 65))
                {
                    continue;
                }
                for y in rim.y + dy - 3..=rim.y + dy + 3 {
                    for x in rim.x + dx - 3..=rim.x + dx + 3 {
                        let text = self.fingerprint([x, y, 84, 21], |x, y| self.red(x, y) >= 65);
                        if differences(&text, &stamp) <= 10 {
                            return if locked {
                                (None, Some(true))
                            } else {
                                (Some(0), None)
                            };
                        }
                    }
                }
            }
        }
        if rim.white >= 4 {
            for y in rim.y + 322..=rim.y + 328 {
                for x in rim.x - 466..=rim.x - 460 {
                    let text = self.fingerprint([x, y, 86, 21], |x, y| self.gray(x, y) >= 125);
                    if differences(
                        &text,
                        if native {
                            &[
                                0x00000202, 0x7e7efe0a, 0x40021078, 0x4004007c, 0x4043882c, 0x4000007c,
                                0x4030fefa, 0x00430000,
                            ]
                        } else {
                            &[
                                0x00100202, 0x40500008, 0x40101078, 0x40144878, 0x403e8428, 0x40020048,
                                0x4030fe7e, 0x00000000,
                            ]
                        },
                    ) <= 10
                    {
                        return (Some(1), None);
                    }
                }
            }
        }
        (None, None)
    }

    pub(super) fn locate(
        &self,
        branch: &WarplanBranch,
        targets: &std::collections::HashMap<u32, u32>,
        view: &mut WarplanView,
    ) {
        let mut left = 0;
        let mut right = 0;
        let mut observed = Vec::new();
        for node in &branch.nodes {
            if !matches!(node.kind.as_str(), "passive" | "choice") {
                continue;
            }
            if let Some(rim) = self.rim(node) {
                left += usize::from(rim.x < 1640);
                right += usize::from(rim.x > 1700);
                observed.push((node, rim));
            }
        }
        // Multiple separated confirmations must agree with the current
        // catalog before even the first mark can be emitted.
        if left < 1 || right < 1 || observed.len() * 2 < branch.nodes.len() {
            return;
        }
        view.located = true;
        // A verified hover card can cover a different node or its badge
        // while leaving part of the ring visible. Hide that mark too.
        let tip = observed.iter().find_map(|(_, r)| {
            let evidence = self.tooltip(*r);
            let bounds = match evidence {
                (_, Some(true)) => [r.x - 525, r.y + 72, r.x - 62, r.y + 464],
                (Some(0), _) => [r.x - 517, r.y - 398, r.x - 55, r.y - 55],
                (Some(1), _) => [r.x - 518, r.y + 68, r.x - 60, r.y + 370],
                _ => return None,
            };
            Some((*r, evidence, bounds))
        });
        for (node, rim) in observed {
            let Some(&target) = targets.get(&node.id) else {
                continue;
            };
            if tip.is_some_and(|(_, _, [l, t, r, b])| {
                rim.x + 32 > l && rim.x - 32 < r && rim.y + 28 > t && rim.y - 50 < b
            }) {
                continue;
            }
            let max = node.ranks.unwrap_or(0);
            let (current, locked) = if max == 1 {
                if let Some((_, evidence, _)) = tip.filter(|(r, _, _)| r.x == rim.x && r.y == rim.y) {
                    evidence
                } else if self.active_path(branch, node.id, rim) {
                    (Some(1), None)
                } else {
                    (None, None)
                }
            } else {
                (self.rank(rim, max, node.kind == "choice"), None)
            };
            let (x, y) = self.pos(rim.x, rim.y);
            view.marks.push(WarplanMark {
                id: node.id,
                x,
                y,
                radius: self.0.px(32),
                target,
                current,
                locked,
            });
        }
    }
}
