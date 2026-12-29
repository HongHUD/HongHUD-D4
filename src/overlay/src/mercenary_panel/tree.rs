//! The game and the planner lay out these nodes differently. A position is
//! only a search region. Require the member's free trait and each target icon.
use super::{pixel, text_band, title, Frame, Mark, Plan};
use crate::{
    build_data::mercenary::Node,
    icon_rim::{RimFrame, RimShape},
    scene_symbols::Symbol,
    ui_layout::Anchor as Side,
};

pub(super) fn page(f: &Frame<'_>) -> bool {
    [1764, 1818, 1948]
        .into_iter()
        .all(|x| pixel(f, x, 402)[1] < 29)
        && title(f)
        && text_band(f, 2012, 250, 47, 21)
        && (1820..=1823).any(|x| text_band(f, x, 328, 80, 20))
        && text_band(f, 1905, 328, 29, 20)
        && [(1998, 238), (2072, 238), (1998, 276), (2072, 276)]
            .into_iter()
            .filter(|&(x, y)| {
                let [r, g, b] = pixel(f, x, y);
                r > 65 && r.saturating_sub(g.max(b)) > 38
            })
            .count()
            >= 3
}

// Search centres in the right-anchored panel. The client node id is local
// to its owner. No icon is inferred from a coordinate or a sibling choice.
const CENTERS: [(usize, usize); 19] = [
    (2096, 465),
    (1939, 595),
    (2251, 595),
    (1861, 706),
    (2018, 706),
    (2173, 705),
    (2330, 706),
    (1861, 891),
    (2018, 924),
    (2173, 924),
    (2330, 892),
    (1782, 1000),
    (1861, 1063),
    (1939, 1095),
    (2018, 1117),
    (2173, 1117),
    (2251, 1095),
    (2330, 1063),
    (2408, 1000),
];

pub(super) struct Target {
    pub node: u32,
    x: usize,
    y: usize,
    square: bool,
    art: Symbol,
}
impl Target {
    pub(super) fn new(n: &Node) -> Option<Self> {
        if n.total_rank != 1 || !super::verified(n) {
            return None;
        }
        let &(x, y) = CENTERS.get(n.id as usize)?;
        let art = Symbol::filtered(&format!("merc-{}", n.skill.icon), 0.68, 28, 60)?;
        Some(Self {
            node: n.id,
            x,
            y,
            square: n.skill.active,
            art,
        })
    }
    fn matches_art(&self, f: &Frame<'_>, x: f32, y: f32) -> bool {
        let sizes = if self.square {
            [71., 68., 74.]
        } else {
            [60., 57., 63.]
        };
        sizes
            .into_iter()
            .any(|size| self.art.score(f, Side::Right, x, y, size) >= 0.61)
    }

    // The selected character's free trait moves with the entire tree. The
    // white controller diamond can be between skills, so it never votes.
    fn origin(&self, f: &Frame<'_>) -> Option<(f32, f32)> {
        let (s, left) = Side::Right.mapping(f.width as i32, f.height as i32);
        let center = (self.x as f32, self.y as f32);
        if self.matches_art(f, center.0 + 0.5, center.1 + 0.5) {
            return Some(center);
        }
        // Search only inside the Mercenary SkillNodes viewport. Leave room
        // for a complete free trait, and a child in the same viewport.
        let (x0, y0) = Side::Right.xy(f.width as i32, f.height as i32, 1750, 350);
        let (x1, y1) = Side::Right.xy(f.width as i32, f.height as i32, 2440, 1030);
        // All four 100 px trait assets have a dark interior rail at
        // 36% of the icon width, then a bronze band at 42–46%. Look for
        // that radial gradient before comparing the member-specific art.
        let side = 60. * s;
        let pad = (side * 0.5).ceil() as i32;
        if x0 < pad || y0 < pad || x1 + pad >= f.width as i32 || y1 + pad >= f.height as i32 {
            return None;
        }
        let rays = [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (-1, -1),
            (-1, 1),
            (1, -1),
        ]
        .map(|(u, v)| {
            let length = if u == 0 || v == 0 {
                side
            } else {
                side * std::f32::consts::FRAC_1_SQRT_2
            };
            [0.36, 0.42, 0.45, 0.47].map(|k| {
                let r = (k * length).round() as i32;
                ((v * r + pad) as usize * f.width + (u * r + pad) as usize) * 4
            })
        });
        let mut peaks = Vec::new();
        let step = (2. * s).round().clamp(1., 3.) as usize;
        for y in (y0..=y1).step_by(step) {
            let row = (y - pad) as usize * f.width;
            for x in (x0..=x1).step_by(step) {
                let start = (row + (x - pad) as usize) * 4;
                let mut votes = 0;
                let mut score = 0;
                for (j, &[inside, a, b, c]) in rays.iter().enumerate() {
                    let ring = |i| {
                        let p = &f.pixels[start + i..];
                        if p[2].saturating_sub(p[0]) > 18 {
                            p[2]
                        } else {
                            0
                        }
                    };
                    let delta = ring(a)
                        .max(ring(b))
                        .max(ring(c))
                        .saturating_sub(f.pixels[start + inside + 2]);
                    votes += i32::from(delta >= 24);
                    score += i32::from(delta.min(100));
                    if (j == 1 && votes == 0) || (j == 3 && votes < 2) {
                        break;
                    }
                }
                if votes >= 6 {
                    peaks.push((score, x, y));
                }
            }
        }
        peaks.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        let mut best = None;
        let mut checked = 0;
        for &(_, x, y) in &peaks {
            let xy = ((x as f32 + 0.5 - left) / s, (y as f32 + 0.5) / s);
            // Duplicate peaks of an already confirmed trait cannot disprove
            // it. Spend the remaining comparisons on competing positions.
            if best.is_some_and(|(u, v)| f32::abs(xy.0 - u) <= 6. && f32::abs(xy.1 - v) <= 6.) {
                continue;
            }
            if checked == 12 {
                break;
            }
            checked += 1;
            if self.matches_art(f, xy.0, xy.1) && best.replace(xy).is_some() {
                return None;
            }
        }
        best
    }

    fn locate(&self, f: &Frame<'_>, shift: (f32, f32)) -> Option<(Mark, crate::icon_rim::IconRim)> {
        let x = self.x as f32 + shift.0;
        let y = self.y as f32 + shift.1;
        let (s, left) = Side::Right.mapping(f.width as i32, f.height as i32);
        let (shape, bezel, radius) = if self.square {
            (RimShape::Square, 40., 52)
        } else {
            (RimShape::Circle, 32., 40)
        };
        // A visible icon center does not establish a complete boundary. In
        // particular a panned row can disappear below MercDetailActions.
        let fits = |u: i32, v: i32| {
            u - radius >= 1706 && u + radius <= 2486 && v - radius >= 300 && v + radius <= 1208
        };
        if !fits(x.round() as _, y.round() as _) {
            return None;
        }
        let live = RimFrame {
            pixels: f.pixels,
            width: f.width,
            height: f.height,
        };
        let scale = bezel * s / shape.nominal_rim(0., 0., 1.).rx;
        let (rim, _) = live.locate_skill(shape, left + x * s, y * s, scale)?;
        let (u, v) = ((rim.x - left) / s, rim.y / s);
        if (u - x).abs() > 5.
            || (v - y).abs() > 5.
            || !fits(u.round() as _, v.round() as _)
            // Artwork can sit off-center inside a raised or unlit rim. The
            // fit owns the mark, not the peak of the icon correlation.
            || (!self.matches_art(f, u, v) && !self.matches_art(f, x + 0.5, y + 0.5))
        {
            return None;
        }
        let (x, y) = (u.round() as i32, v.round() as i32);
        Some((
            Mark::Ring {
                x,
                y,
                radius,
                matched: self.selected(f, x as usize, y as usize),
            },
            rim,
        ))
    }
    // Inspect four different rim sectors. A red progression line or an
    // exclusion cross can touch one sector without proving investment.
    fn selected(&self, f: &Frame<'_>, x: usize, y: usize) -> bool {
        let radius = if self.square { 40 } else { 32 };
        let mut sectors = [0u8; 4];
        for r in radius - 2..=radius + 2 {
            for d in [0, 2, 4] {
                for (hits, (a, b)) in sectors.iter_mut().zip([
                    (x - r, y + d),
                    (x + r, y - d),
                    (x + d, y - r),
                    (x - d, y + r),
                ]) {
                    let [red, green, blue] = pixel(f, a, b);
                    *hits += u8::from(red >= 60 && red / 2 > green.max(blue));
                }
            }
        }
        sectors.into_iter().all(|n| n >= 4)
    }
}

#[cfg_attr(test, derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    name: &'static str,
    ids: [Option<u32>; 6],
    #[cfg(test)]
    edges: [Option<[i32; 4]>; 6],
    marks: [Option<Mark>; 6],
    total: u8,
}

pub(super) fn read(plan: &Plan, f: &Frame<'_>) -> Option<Reading> {
    if plan.nodes.len() > 6 || plan.nodes.iter().all(Option::is_none) {
        return None;
    }
    let free = plan.free.as_ref()?;
    let (u, v) = free.origin(f)?;
    let shift = (u - free.x as f32, v - free.y as f32);
    let mut marks = [None; 6];
    let mut ids = [None; 6];
    #[cfg(test)]
    let mut edges = [None; 6];
    let mut count = 0;
    for n in plan.nodes.iter().flatten() {
        if let Some((mark, _rim)) = n.locate(f, shift) {
            ids[count] = Some(n.node);
            #[cfg(test)]
            {
                edges[count] = Some(
                    [
                        _rim.x - _rim.rx,
                        _rim.x + _rim.rx,
                        _rim.y - _rim.ry,
                        _rim.y + _rim.ry,
                    ]
                    .map(|p| p.round() as i32),
                );
            }
            marks[count] = Some(mark);
            count += 1;
        }
    }
    (count != 0).then_some(Reading {
        name: plan.targets[0]?,
        ids,
        #[cfg(test)]
        edges,
        marks,
        total: plan.nodes.len() as u8,
    })
}

impl Reading {
    pub(super) fn report(self) -> serde_json::Value {
        // Node IDs restart for each hireling. Retain the owner and the
        // visible IDs in the same order as the measured ring rectangles.
        let nodes = self
            .ids
            .into_iter()
            .zip(self.marks)
            .filter_map(|(id, mark)| {
                let Mark::Ring { matched, .. } = mark? else {
                    return None;
                };
                Some(serde_json::json!({ "id": id?, "selected_rim": matched }))
            })
            .collect::<Vec<_>>();
        serde_json::json!({ "page": "tree", "member": self.name, "total": self.total, "nodes": nodes })
    }

    pub(super) fn marks(self) -> [Option<Mark>; 6] {
        self.marks
    }
    pub(super) fn summary(self) -> String {
        let visible = self.marks.iter().flatten().count();
        let n = self
            .marks
            .iter()
            .filter(|m| matches!(m, Some(Mark::Ring { matched: true, .. })))
            .count();
        let mut s = format!("{} · 攻略技能确认已选 {n}/{}", self.name, self.total);
        if visible != n {
            s.push_str(" · 白圈表示尚未确认");
        }
        let hidden = self.total as usize - visible;
        if hidden > 0 {
            s.push_str(&format!(" · {hidden} 处待核"));
        }
        s
    }
}
