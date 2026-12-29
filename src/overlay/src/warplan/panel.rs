//! Native panel geometry, image sampling and controller tree anchors.
use super::{Frame, Mouse, Panel, WarplanBranch};

impl<'a> Panel<'a> {
    pub(super) fn new(frame: &Frame<'a>) -> Option<Self> {
        let (w, h) = (frame.width, frame.height);
        if h < 576 || w < h * 5 / 4 || frame.pixels.len() != w * h * 4 {
            return None;
        }
        Some(Self {
            pixels: frame.pixels,
            width: w as i32,
            height: h as i32,
            scale: h as f32 / 1440.0,
            sidebar: {
                // The standalone Activities page retains the character tab
                // strip. Its tree is five UI pixels right of the dual pane.
                // Sample inside the red rails, clear of the white scroll
                // icon and of the bevel (which can be almost black on pad).
                let center = 2515 - crate::ui_layout::tab_shift(frame);
                [17, 21, 57, 61].into_iter().filter(|&y| {
                    [center - 11, center + 11].into_iter().all(|x| {
                        let [r, g, b] = crate::ui_layout::Anchor::Right.sample(frame, x, y);
                        r > 78 && r.saturating_sub(g.max(b)) > 45
                    })
                }).count() >= 3
            },
        })
    }

    pub(super) fn px(&self, n: i32) -> i32 {
        (n as f32 * self.scale).round() as i32
    }

    pub(super) fn color(&self, x: i32, y: i32) -> [i32; 3] {
        if !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return [0; 3];
        }
        let offset = ((y * self.width + x) * 4) as usize;
        let p = &self.pixels[offset..offset + 3];
        [p[2] as i32, p[1] as i32, p[0] as i32]
    }

    pub(super) fn light(&self, x: i32, y: i32) -> i32 {
        let [r, g, b] = self.color(x, y);
        (r + 2 * g + b) / 4
    }

    // The two side panels are attached to opposite edges, not centered in
    // the viewport. The tree itself can move independently of the header.
    pub(super) fn right(&self, x: i32) -> i32 {
        self.width + self.px(x - 2560)
    }

    // Each row encodes 32 cells of the observed zh-CN caption. Majority
    // sampling avoids trusting a few bright pixels or a selected tab alone.
    fn label(&self, rect: [i32; 4], rows: [u32; 8], ink: impl Fn([i32; 3]) -> bool) -> u32 {
        let [x, y, w, h] = rect;
        let origin = if x > 1280 { self.width - self.px(2560) } else { 0 };
        let mut errors = 0;
        for (j, row) in rows.into_iter().enumerate() {
            let mut got = 0u32;
            for i in 0..32 {
                let mut on = 0;
                for dy in 0..3 {
                    for dx in 0..3 {
                        let u = (i * 6 + dx * 2 + 1) * w / (32 * 6);
                        let v = (j as i32 * 6 + dy * 2 + 1) * h / (8 * 6);
                        let map = |n| ((n as f32 + 0.5) * self.scale) as i32;
                        on += ink(self.color(origin + map(x + u), map(y + v))) as i32;
                    }
                }
                if on >= 4 {
                    got |= 1 << i;
                }
            }
            errors += (row ^ got).count_ones();
        }
        errors
    }

    pub(super) fn page(&self) -> bool {
        // A standalone panel has no left title. Require both the active
        // activity icon and a unique branch with its matching caption.
        if self.sidebar {return Mouse(self).branch().is_some();}
        // Reject gameplay and unrelated tabs before reading any glyphs.
        let mut plate = 0;
        for x in [166, 278, 659, 770] {
            let x = self.px(x);
            let light = self.light(x, self.px(130));
            let edge = self.light(x, self.px(95)).max(self.light(x, self.px(168)));
            if light < 45 || light * 3 < edge * 5 {
                return false;
            }
            plate += light;
        }
        // The opposite panel can dim when focus moves to the activity tree.
        let ink = plate / 2;
        self.label(
            [389, 114, 160, 33],
            [
                0x0e120034, 0x3e103454, 0x1a103434, 0x1a124064, 0x1e12787a, 0x1416002a, 0x0416006a, 0x2810085a,
            ],
            |[r, g, b]| r + 2 * g + b < ink,
        ) <= 50
    }

    pub(super) fn level(&self) -> Option<u32> {
        // Only the observed "0/7" is evidenced. Never infer ranks from a
        // branch level, an empty points counter or a dimmed node.
        if self.light(self.right(2431), self.px(264)) > 24 {
            return None;
        }
        (self.label(
            [2424, 254, 36, 20],
            [
                0x3ff600f8, 0x3876031c, 0x0803060c, 0x0c01860c, 0x0600c60c, 0x0700660c, 0x0380771c,
                0x018031f8,
            ],
            |[r, g, b]| r + 2 * g + b > 136,
        ) <= 21)
            .then_some(0)
    }

    pub(super) fn available(&self) -> Option<u32> {
        if self.color(self.right(1783), self.px(286))[0] > 30 {
            return None;
        }
        (self.label(
            [1772, 270, 22, 31],
            [
                0x00000000, 0x07f81f80, 0x1ff00ff0, 0x7fc00ff8, 0x7fc00ff8, 0x1ff00ff0, 0x0ff01fe0,
                0x00387800,
            ],
            |[r, g, b]| r - g.max(b) > 40,
        ) <= 24)
            .then_some(0)
    }

    pub(super) fn root(&self) -> Result<Option<(i32, i32)>, ()> {
        // White diamond with darker inner and outer rails at all four sides.
        // Locate it in the viewport; the nominal header position is not a pose.
        let mut best = 0;
        let mut found: Option<(i32, i32)> = None;
        for y in (380..=1150).step_by(3) {
            for x in (1730..=2450).step_by(3) {
                let (x, y) = (self.right(x), self.px(y));
                if self.light(x, y - self.px(45)) < 57 {
                    continue;
                }
                let mut score = 0;
                let mut votes = 0;
                for sx in [-1, 1] {
                    for sy in [-1, 1] {
                        for dx in [6, 13, 33, 40] {
                            let l = |d| self.light(x + sx * self.px(dx), y + sy * self.px(d - dx));
                            let center = l(46);
                            let contrast = center - l(36).max(l(56));
                            if center > 57 && contrast > 20 {
                                score += contrast;
                                votes += 1;
                            }
                        }
                    }
                }
                if votes < 10 {
                    continue;
                }
                // Reject two disjoint roots instead of picking one by scan order.
                if found.is_some_and(|(u, v)| (u - x).abs().max((v - y).abs()) > self.px(10)) {
                    return Err(());
                }
                if score > best {
                    best = score;
                    found = Some((x, y));
                }
            }
        }
        Ok(found)
    }

    fn ring(&self, x: i32, y: i32) -> bool {
        if x < self.right(1710) || x > self.right(2470) || y < self.px(382) || y > self.px(1162) {
            return false;
        }
        // Coloured inner disc and desaturated metal border. Do not mark a
        // projected coordinate where the rim is obscured or offscreen.
        let mut votes = 0;
        for (dx, dy) in [
            (22, 0),
            (15, 15),
            (0, 22),
            (-15, 15),
            (-22, 0),
            (-15, -15),
            (0, -22),
            (15, -15),
        ] {
            let chroma = |dx, dy| {
                let [r, g, b] = self.color(x + self.px(dx), y + self.px(dy));
                r.max(g) - b
            };
            let inner = chroma(dx, dy);
            let outer = chroma(dx * 3 / 2, dy * 3 / 2);
            if inner >= 2 && inner >= outer + 2 && outer <= 3 {
                votes += 1;
            }
        }
        votes >= 5
    }

    pub(super) fn locate(&self, branch: &WarplanBranch, (x, y): (i32, i32)) -> Option<Vec<(u32, i32, i32)>> {
        let root = branch.nodes.iter().find(|n| n.kind == "root")?;
        let mut hits = Vec::new();
        for node in &branch.nodes {
            if !matches!(node.kind.as_str(), "passive" | "choice") {
                continue;
            }
            // Catalog axes are in different units. Both are relative to the
            // actual root, not a node ID, array order or a build's targets.
            let dx = (node.x - root.x) * self.scale * (100.0 / 800.0);
            let dy = (node.y - root.y) * self.scale * (112.5 / 480.0);
            let (nx, ny) = (
                x.saturating_add(dx.round() as i32),
                y.saturating_add(dy.round() as i32),
            );
            if self.ring(nx, ny) {
                hits.push((node.id, nx, ny));
            }
        }
        // Independent agreement on both sides of the tree.
        (hits.len() >= 3 && hits.iter().any(|&(_, nx, _)| nx < x) && hits.iter().any(|&(_, nx, _)| nx > x))
            .then_some(hits)
    }
}

impl Mouse<'_> {
    pub(super) fn pos(&self, x: i32, y: i32) -> (i32, i32) {
        let x = x + if self.0.sidebar { 5 } else { 0 };
        let h = self.0.height;
        let scale = |n: i32| ((2 * n + 1) * h).div_euclid(2304);
        (self.0.width + scale(x - 2048), scale(y))
    }

    pub(super) fn rgb(&self, x: i32, y: i32) -> [i32; 3] {
        let (x, y) = self.pos(x, y);
        self.0.color(x, y)
    }

    pub(super) fn gray(&self, x: i32, y: i32) -> i32 {
        let (x, y) = self.pos(x, y);
        self.0.light(x, y)
    }

    pub(super) fn red(&self, x: i32, y: i32) -> i32 {
        let [r, g, b] = self.rgb(x, y);
        r - g.max(b)
    }

    pub(super) fn fingerprint(&self, [x, y, w, h]: [i32; 4], ink: impl Fn(i32, i32) -> bool) -> [u32; 8] {
        std::array::from_fn(|j| {
            let dy = (2 * j as i32 + 1) * h / 16;
            let mut row = 0;
            for i in 0..32 {
                let dx = (2 * i + 1) * w / 64;
                row |= u32::from(ink(x + dx, y + dy)) << i;
            }
            row
        })
    }

    // The tree and title dim together while focus is on the left.
    pub(super) fn dimmed(&self) -> bool {
        !(1630..1700)
            .step_by(2)
            .any(|x| (172..193).step_by(3).any(|y| self.gray(x, y) > 140))
    }
}
