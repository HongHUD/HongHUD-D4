//! The game and the planner lay out these nodes differently. A position is
//! only a search region. Require the member's free trait and each target icon.
use super::{pixel, text_band, title, Frame, Mark, Plan};
use crate::{build_data::mercenary::Node, scene_symbols::Symbol, ui_layout::Anchor as Side};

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
    small: Symbol,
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
            small: Symbol::filtered(
                &format!("merc-{}", n.skill.icon),
                0.68,
                28,
                if n.skill.active { 36 } else { 30 },
            )?,
        })
    }
    fn visible(&self, f: &Frame<'_>) -> bool {
        let (x, y) = (self.x as f32 + 0.7, self.y as f32 + 0.6);
        let sizes = if self.square {
            [71., 68., 74.]
        } else {
            [60., 57., 63.]
        };
        sizes.into_iter().any(|size| {
            self.art.score(f, Side::Right, x, y, size) >= 0.61
                || (f.height < 1080 && self.small.score(f, Side::Right, x, y, size) >= 0.61)
        })
    }
    // Inspect four different rim sectors. A red progression line or an
    // exclusion cross can touch one sector without proving investment.
    fn selected(&self, f: &Frame<'_>) -> bool {
        let (x, y) = (self.x, self.y);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    name: &'static str,
    marks: [Option<Mark>; 6],
    total: u8,
}

pub(super) fn read(plan: &Plan, f: &Frame<'_>) -> Option<Reading> {
    if plan.nodes.is_empty() || plan.nodes.len() > 6 || !plan.free.as_ref()?.visible(f) {
        return None;
    }
    let mut marks = [None; 6];
    let mut count = 0;
    for n in &plan.nodes {
        if n.visible(f) {
            marks[count] = Some(Mark::Ring {
                x: n.x as i32,
                y: n.y as i32,
                radius: if n.square { 52 } else { 40 },
                matched: n.selected(f),
            });
            count += 1;
        }
    }
    (count != 0).then_some(Reading {
        name: plan.targets[0]?,
        marks,
        total: plan.nodes.len() as u8,
    })
}

impl Reading {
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
            s.push_str(" · 白圈为待选目标");
        }
        let hidden = self.total as usize - visible;
        if hidden > 0 {
            s.push_str(&format!(" · {hidden} 处待核"));
        }
        s
    }
}
