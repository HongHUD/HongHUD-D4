//! zhCN mercenary panels, right anchored. Goals belong to the selected
//! snapshot. Active members must be read again on every fresh frame.
use crate::build_data::{
    mercenary::{Member, Node, Opportunity},
    BuildData,
};
use crate::paragon::Frame;
use crate::{scene_symbols::Symbol, ui_layout::Anchor};
use std::sync::LazyLock;
mod names;
mod reinforce;
mod tree;

const RAHEIR: (&str, &str) = ("Mercenary_ShieldBearer", "拉赫尔");
const VARYANA: (&str, &str) = ("Mercenary_BerserkerCrone", "瓦尔亚纳");
const ALDKIN: (&str, &str) = ("Mercenary_CursedChild", "奥德金");

fn identity(member: &Member) -> Option<(&'static str, &'static str)> {
    [RAHEIR, ALDKIN, ("Mercenary_BountyHunter", "苏波"), VARYANA]
        .into_iter()
        .find(|&(key, name)| member.key == key && member.name == name)
}

#[derive(serde::Deserialize)]
struct Catalog {
    members: Vec<Member>,
    opportunities: Vec<Opportunity>,
}
static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/mercenaries.json")))
        .expect("client mercenary catalog")
});

fn verified(node: &Node) -> bool {
    CATALOG
        .members
        .iter()
        .find(|m| m.key == node.skill.owner)
        .is_some_and(|member| {
            member.nodes.iter().any(|n| {
                n.id == node.id
                    && n.key == node.key
                    && n.skill.id == node.skill.id
                    && n.skill.icon == node.skill.icon
                    && n.skill.active == node.skill.active
                    && n.no_interact == node.no_interact
            })
        })
}

fn clean_text(text: &str) -> String {
    let mut tag = false;
    text.chars()
        .filter(|&ch| match ch {
            '{' => {
                tag = true;
                false
            }
            '}' => {
                tag = false;
                false
            }
            _ => !tag,
        })
        .collect()
}

pub(crate) struct SupportGoal {
    pub icon: u32,
    pub name: String,
    pub trigger: Option<(u32, String)>,
}

pub(crate) struct Plan {
    pub support: Option<SupportGoal>,
    #[cfg(test)]
    pub(crate) primary: &'static str,
    #[cfg(test)]
    pub(crate) selected: Vec<u32>,
    free: Option<tree::Target>,
    // Each non-free author pick owns a slot, even if its icon is unknown.
    nodes: Vec<Option<tree::Target>>,
    targets: [Option<&'static str>; 2],
    reinforcement: Option<reinforce::Target>,
}

impl Plan {
    pub(crate) fn new(build: &BuildData, index: usize) -> Option<Self> {
        let plan = build.mercenary_plan(index)?;
        let primary = plan.primary.and_then(identity);
        let reinforcement = plan.support.as_ref().and_then(reinforce::Target::new);
        let support = plan
            .support
            .as_ref()
            .filter(|s| verified(s.skill))
            .and_then(|p| identity(p.member));
        if primary.is_none() && support.is_none() {
            return None;
        }
        let details = plan
            .support
            .as_ref()
            .filter(|_| support.is_some())
            .map(|p| SupportGoal {
                icon: p.skill.skill.icon,
                name: p.skill.skill.name.clone(),
                trigger: p
                    .opportunity
                    .filter(|o| {
                        CATALOG
                            .opportunities
                            .iter()
                            .any(|a| a.key == o.key && a.icon == o.icon)
                    })
                    .map(|o| (o.icon, clean_text(&o.desc))),
            });
        let free = plan
            .primary
            .and_then(|owner| owner.nodes.iter().find(|n| n.no_interact))
            .and_then(tree::Target::new);
        let mut nodes = plan
            .selected
            .iter()
            .filter(|p| !p.node.no_interact)
            .map(|p| tree::Target::new(p.node))
            .collect::<Vec<_>>();
        nodes.sort_by_key(|n| n.as_ref().map(|target| target.node));
        Some(Self {
            #[cfg(test)]
            primary: primary.map_or("", |p| p.0),
            #[cfg(test)]
            selected: nodes.iter().flatten().map(|n| n.node).collect(),
            free,
            nodes,
            support: details,
            targets: [primary.map(|p| p.1), support.map(|p| p.1)],
            reinforcement,
        })
    }

    pub fn portrait(&self, role: usize) -> Option<(&'static str, u32)> {
        let name = (*self.targets.get(role)?)?;
        PORTRAITS.into_iter().find(|p| p.0 == name)
    }

    pub(crate) fn read(&self, f: &Frame<'_>) -> Option<View> {
        if !tab(f) {
            return None;
        }
        if !home(f) {
            return if tree::page(f) {
                tree::read(self, f).map(View::Tree)
            } else if reinforce::page(f) {
                self.reinforcement
                    .as_ref()?
                    .read(f)
                    .map(View::Reinforcement)
            } else {
                None
            };
        }
        let rows = std::array::from_fn(|i| {
            let target = self.targets[i]?;
            let owner = active(f, i)?;
            let active = PORTRAITS[owner].0;
            let line = names::line(f, i, owner, active == target)?;
            Some(Reading { target, active, line })
        });
        rows.iter().any(Option::is_some).then_some(View::Home(rows))
    }
}

#[cfg_attr(test, derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    target: &'static str,
    active: &'static str,
    line: (i32, i32, i32),
}

#[cfg_attr(test, derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Home([Option<Reading>; 2]),
    Tree(tree::Reading),
    Reinforcement(reinforce::Reading),
}

#[cfg_attr(test, derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Line {
        x: i32,
        y: i32,
        w: i32,
        matched: bool,
    },
    Ring {
        x: i32,
        y: i32,
        radius: i32,
        matched: bool,
    },
}

impl View {
    pub(crate) fn report(self) -> serde_json::Value {
        match self {
            Self::Tree(tree) => tree.report(),
            Self::Reinforcement(view) => view.report(),
            Self::Home(rows) => {
                let role = |r: Reading| serde_json::json!({
                    "active": r.active, "matched": r.active == r.target,
                });
                serde_json::json!({
                    "page": "home", "primary": rows[0].map(role), "reinforcement": rows[1].map(role),
                })
            }
        }
    }

    pub fn member_met(self, role: usize) -> bool {
        matches!(self,Self::Home(rows) if rows.get(role).copied().flatten().is_some_and(|r|r.target==r.active))
    }
    pub fn reinforcement_met(self) -> (bool, bool) {
        let Self::Reinforcement(r) = self else {
            return (false, false);
        };
        let marks = r.marks();
        let yes = |m| matches!(m, Some(Mark::Ring { matched: true, .. }));
        (yes(marks[0]), yes(marks[1]))
    }
    pub(crate) fn marks(self) -> [Option<Mark>; 6] {
        let rows = match self {
            Self::Home(rows) => rows,
            Self::Tree(tree) => return tree.marks(),
            Self::Reinforcement(view) => return view.marks(),
        };
        let mut marks = [None; 6];
        for (i, row) in rows.into_iter().enumerate() {
            let Some(row) = row else { continue };
            // A mismatch points to the role caption, never the wrong name.
            let matched = row.active == row.target;
            let (x, y, w) = row.line;
            marks[i] = Some(Mark::Line { x, y, w, matched });
        }
        marks
    }

    pub(crate) fn summary(self) -> String {
        let rows = match self {
            Self::Home(rows) => rows,
            Self::Tree(tree) => return tree.summary(),
            Self::Reinforcement(view) => return view.summary(),
        };
        let mut parts = Vec::new();
        for (role, row) in ["主佣兵", "援兵"].into_iter().zip(rows) {
            let Some(Reading { target, active, .. }) = row else {
                continue;
            };
            parts.push(if target == active {
                format!("{role} {active}已激活 · 符合攻略")
            } else {
                format!("{role} {active}已激活 · 攻略选{target}")
            });
        }
        parts.join("  |  ")
    }
}

fn pixel(f: &Frame<'_>, x: usize, y: usize) -> [u8; 3] {
    Anchor::Right.sample(f, x, y)
}
// Check a full text band instead of single pixels. Scaling a thin stroke
// can shift it by one pixel or blend it with the background.
fn text_band(f: &Frame<'_>, x: usize, y: usize, w: usize, h: usize) -> bool {
    let mut ink = 0;
    let mut occupied = 0;
    for i in 0..20 {
        let before = ink;
        for j in 0..8 {
            let [r, g, b] = pixel(f, x + w * i / 20, y + h * j / 8);
            if r >= 116 && g >= 108 && b >= 90 {
                ink += 1;
            }
        }
        if ink - before >= 1 {
            occupied += 1;
        }
    }
    occupied >= 10 && (19..=127).contains(&ink)
}

fn dark_label(f: &Frame<'_>, x: usize, y: usize, w: usize) -> bool {
    let mut dark = 0;
    let mut light = 0;
    for i in 0..24 {
        for j in 0..8 {
            let g = pixel(f, x + w * i / 24, y + j * 3)[1];
            dark += usize::from(g < 84);
            light += usize::from(g > 125);
        }
    }
    dark >= 22 && light >= 90
}
fn title(f: &Frame<'_>) -> bool {
    dark_label(f, 2040, 159, 100)
}

pub(crate) fn tab(f: &Frame<'_>) -> bool {
    let shift=crate::ui_layout::tab_shift(f);
    crate::ui_layout::valid(f)
        && [(2425, 17), (2465, 17), (2426, 59), (2464, 59)]
            .into_iter()
            .filter(|&(x, y)| {
                let [r, g, b] = pixel(f, x-shift, y);
                r >= 90 && r.saturating_sub(g.max(b)) >= 60
            })
            .count()
            >= 3
        && text_band(f, 1680, 27, 91, 22)
}

fn rail(f: &Frame<'_>, row: usize) -> bool {
    let y = 446 + row * 492;
    [1925, 2006, 2133, 2220].into_iter().all(|x| {
        let bright = (y - 2..=y + 1).map(|yy| pixel(f, x, yy)[1]).max().unwrap();
        let dark = (y + 2..=y + 5).map(|yy| pixel(f, x, yy)[1]).min().unwrap();
        bright >= 47 && dark < 36 && bright.saturating_sub(dark) >= 37
    })
}
fn home(f: &Frame<'_>) -> bool {
    [1975, 2192].into_iter().all(|x| pixel(f, x, 127)[1] >= 110)
        && (rail(f, 0) || rail(f, 1))
        && dark_label(f, 2034, 123, 120)
}
pub(crate) fn page(f: &Frame<'_>) -> bool {
    tab(f) && (home(f) || tree::page(f) || reinforce::page(f))
}

#[cfg(test)]
pub(crate) fn replay_panel(f: &Frame<'_>) -> Option<&'static str> {
    if !tab(f) {
        return None;
    }
    if home(f) {
        Some("home")
    } else if tree::page(f) {
        Some("tree")
    } else {
        reinforce::page(f).then_some("reinforcement")
    }
}

const PORTRAITS: [(&str, u32); 4] = [
    (RAHEIR.1, 368947344),
    (VARYANA.1, 2084470855),
    (ALDKIN.1, 4012941160),
    ("苏波", 3642488718),
];
fn active(f: &Frame<'_>, row: usize) -> Option<usize> {
    let y = 492 * row;
    let x = 1922 - 5 * row;
    if !rail(f, row)
        || !text_band(f, x, 351 + y, if row == 0 { 145 } else { 42 }, 22)
    {
        return None;
    }
    static FACES: LazyLock<[Symbol; 4]> = LazyLock::new(|| {
        PORTRAITS.map(|(_, id)| Symbol::new(&format!("scene-{id}"), 0.65, 25).unwrap())
    });
    let mut scores = std::array::from_fn::<_, 4, _>(|i| {
        (
            i,
            FACES[i].score(
                f,
                Anchor::Right,
                1810.5 - 4. * row as f32,
                377.5 + y as f32,
                116.,
            ),
        )
    });
    scores.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
    let (i, score) = scores[0];
    // Portrait and printed name must agree. With a moving tooltip a partial
    // portrait from the previous role is not reliable by itself.
    if score < 0.82 || score - scores[1].1 < 0.13 {
        return None;
    }
    Some(i)
}

#[cfg(test)]
mod tests;
