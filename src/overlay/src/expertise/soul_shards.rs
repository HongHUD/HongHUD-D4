//! zhCN, right anchored. The four main crystals are stable across the five hover
//! states. A white ring is only pointer focus. Fragment icons change by group.
use super::{distance, mask, pixel, BuildData, CharacterClass, Frame, Mask};
use crate::{
    scene_symbols::{self, Symbol},
    ui_layout::Anchor,
};

const TAB: Mask = [
    0xc874b430fc808080,
    0xa4fc94e8a8a0a080,
    0x3033323bb292fa00,
    0x23434b4a47444f43,
];
const TITLE: Mask = [
    0x40641a4808202070,
    0x00a4d4c028f02040,
    0x00424051f1212100,
    0x0082828202000402,
];

pub(crate) fn tab(f: &Frame<'_>) -> bool {
    crate::ui_layout::valid(f)
        && crate::ui_layout::mechanic_selected(f)
        && Anchor::Right.lettering(f, (1685, 26), (3, 3), &TAB, false) >= 0.65
}

pub(crate) fn page(f: &Frame<'_>) -> bool {
    tab(f) && Anchor::Right.lettering(f, (2019, 123), (4, 4), &TITLE, true) >= 0.68
}

struct Shard {
    key: &'static str,
    name: &'static str,
    x: usize,
    ink: fn([u8; 3]) -> bool,
    glyph: Mask,
}

// In client order. Each position is identified by a separate tooltip title,
// not table order or the accessory's A/B/C suffix. Sample the whole crystal,
// including the top part hidden by a fragment description.
#[rustfmt::skip]
const SHARDS: [Shard; 4] = [
    Shard { key:"Warlock_ClassMechanic_Legion", name:"军团碎片", x:1840,
        ink:|[r,g,b]| b > 58 && r.saturating_sub(b) > 12 && b.saturating_sub(g) > 20,
        glyph:[0x0000000080000000,0xe0d8c4fffcfc4000,0x073ffffffffffc62,0x000001070f030100] },
    Shard { key:"Warlock_ClassMechanic_Vanguard", name:"先锋碎片", x:2010,
        ink:|[r,g,b]| r >= 110 && r.saturating_sub(g) > 20 && g.saturating_sub(b) > 27,
        glyph:[0x00c0f0fe00000000,0xe0fffff0fffff078,0xffffffffffdd6200,0x000767671f6f0000] },
    Shard { key:"Warlock_ClassMechanic_Mastermind", name:"战术大师碎片", x:2180,
        ink:|[r,g,b]| b >= 95 && b.saturating_sub(r) > 16 && b.saturating_sub(g) > 35,
        glyph:[0xf0fcfbfce0000000,0x67ffffff7f273ce0,0x139fc3f90306180b,0x0001357ffc000000] },
    Shard { key:"Warlock_ClassMechanic_Ritualist", name:"仪祭者碎片", x:2350,
        ink:|[r,g,b]| r >= 95 && r.saturating_sub(g) > 68 && r.saturating_sub(b) > 50,
        glyph:[0x000000a0f8f0c040,0x80e8fffffff9ff12,0xffffffffffff1402,0x0307070707010000] },
];

impl Shard {
    fn visible(&self, f: &Frame<'_>) -> bool {
        if distance(mask(f, (self.x - 46, 1055), (3, 16), self.ink), self.glyph) <= 6 {
            return true;
        }
        if f.height == 1440 {
            return false;
        }
        // Filtered edges change hue when downsampling. Require the native
        // artwork AND the group-specific color in both halves of the gem.
        static GEMS: std::sync::LazyLock<Vec<Option<Symbol>>> = std::sync::LazyLock::new(|| {
            SHARDS
                .iter()
                .map(|shard| {
                    Symbol::filtered(
                        &format!("scene-{}", scene_symbols::power(shard.key)?),
                        0.55,
                        28,
                        108,
                    )
                })
                .collect()
        });
        let Some(i) = SHARDS.iter().position(|s| s.key == self.key) else {
            return false;
        };
        let mut total = 0;
        let mut common = 0;
        for (block, bits) in self.glyph.iter().enumerate() {
            for j in 0..64 {
                if (bits >> j) & 1 == 0 {
                    continue;
                }
                total += 1;
                common += usize::from((self.ink)(pixel(
                    f,
                    self.x - 46 + (8 * block + j % 8) * 3,
                    1055 + (j / 8) * 16,
                )));
            }
        }
        common * 10 >= total * 8
            && GEMS[i].as_ref().is_some_and(|art| {
                art.score(
                    f,
                    Anchor::Right,
                    [1842., 2011., 2180., 2350.][i],
                    1113.,
                    216.,
                ) > 0.64
            })
    }
}

fn selection_path(f: &Frame<'_>) -> Option<(usize, usize)> {
    // A single connected red path must run from a visible main crystal to
    // one lower socket. The endpoint identifies a socket, never its name.
    let red = |x, y| {
        let [r, g, b] = pixel(f, x, y);
        r.saturating_sub(g.max(b)) >= 95
    };
    let mut top = SHARDS
        .iter()
        .enumerate()
        .filter(|(_, s)| (1186..1194).all(|y| red(s.x, y)));
    let (i, shard) = top.next()?;
    let mut ends = ENDS
        .into_iter()
        .filter(|&x| (1201..1206).all(|y| red(x, y)));
    let end = ends.next()?;
    if top.next().is_some() || ends.next().is_some() || !shard.visible(f) {
        return None;
    }
    (shard.x.min(end)..=shard.x.max(end))
        .step_by(6)
        .all(|x| red(x, 1197))
        .then_some((i, end))
}

#[cfg(test)]
fn selected(f: &Frame<'_>) -> Option<usize> {
    selection_path(f).map(|s| s.0)
}

const ENDS: [usize; 3] = [1958, 2095, 2232];
fn fragment_visible(f: &Frame<'_>, shard: usize, index: usize) -> bool {
    static FRAGMENTS: std::sync::LazyLock<[[Option<Symbol>; 3]; 4]> =
        std::sync::LazyLock::new(|| {
            std::array::from_fn(|s| {
                std::array::from_fn(|i| {
                    let key = format!("{}_{}", SHARDS[s].key, ["A", "B", "C"][i]);
                    Symbol::filtered(
                        &format!("scene-{}", scene_symbols::power(&key)?),
                        0.76,
                        26,
                        62,
                    )
                })
            })
        });
    let x = [1959., 2098., 2237.][index];
    FRAGMENTS[shard][index].as_ref().is_some_and(|icon| {
        [62., 60., 64.]
            .into_iter()
            .any(|size| icon.score(f, Anchor::Right, x, 1254., size) > 0.76)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    target: usize,
    fragment: Option<usize>,
}

impl Plan {
    pub(crate) fn new(build: &BuildData, index: usize) -> Option<Self> {
        if build.class_name != "Warlock" {
            return None;
        }
        // The shared decoder checks version, variant number, unique class
        // keys and group/category consistency, regardless of source order.
        let plan = build.class_plan(index)?;
        let primary = plan.choices.first()?;
        let target = SHARDS.iter().position(|s| primary.key == s.key)?;
        let fragment = if let Some(choice) = plan.choices.get(1) {
            let suffix = choice.key.strip_prefix(SHARDS[target].key)?;
            scene_symbols::power(choice.key)?;
            Some(["_A", "_B", "_C"].iter().position(|&k| k == suffix)?)
        } else {
            None
        };
        Some(Self { target, fragment })
    }

    pub(crate) fn read(self, f: &Frame<'_>, class: Option<CharacterClass>) -> Option<View> {
        if class != Some(CharacterClass::Warlock) || !page(f) || !SHARDS[self.target].visible(f) {
            return None;
        }
        let path = selection_path(f);
        let selected = path.map(|p| p.0);
        let fragment = self
            .fragment
            .filter(|&i| selected == Some(self.target) && fragment_visible(f, self.target, i))
            .map(|i| path.is_some_and(|p| p.1 == ENDS[i]));
        Some(View {
            plan: self,
            selected,
            fragment,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct View {
    plan: Plan,
    selected: Option<usize>,
    pub(crate) fragment: Option<bool>,
}

impl View {
    #[cfg(test)]
    pub(crate) fn replay(self) -> serde_json::Value {
        serde_json::json!({
            "target": SHARDS[self.plan.target].key,
            "current": self.selected.map(|i| SHARDS[i].key),
            "selected": self.selected.map(|i| i == self.plan.target),
            "fragment_selected": self.fragment,
        })
    }

    pub(crate) fn matched(self) -> bool {
        self.selected == Some(self.plan.target)
    }

    pub(crate) fn fragment_line(self) -> Option<(i32, i32, i32, bool)> {
        Some((
            ENDS[self.plan.fragment?] as i32 - 34,
            1304,
            68,
            self.fragment?,
        ))
    }

    // Between the bottom of a hovered main tooltip and the top of the gem.
    pub(crate) fn line(self) -> (i32, i32, i32) {
        (SHARDS[self.plan.target].x as i32 - 48, 1023, 96)
    }

    pub(crate) fn summary(self, build: &BuildData, index: usize) -> String {
        let target = build
            .class_hint(index, Some("Warlock"))
            .unwrap_or(SHARDS[self.plan.target].name);
        let current = match self.selected {
            Some(_) if self.matched() => "主碎片已选".to_owned(),
            Some(i) => format!("当前为{}", SHARDS[i].name),
            None => "当前主碎片待确认".to_owned(),
        };
        let next = match (self.plan.fragment, self.selected) {
            (None, _) => "",
            (Some(_), Some(_)) if !self.matched() => " · 换组后再核对残片",
            _ if self.fragment == Some(true) => " · 残片已选",
            _ if self.fragment == Some(false) => " · 残片未选",
            _ => " · 残片待核对",
        };
        format!("攻略 · {target}  |  {current}{next}")
    }
}

#[cfg(test)]
mod tests;
