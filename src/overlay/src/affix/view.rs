//! Display semantics for one matched target, including optional paired effects.
use super::{comparison, sockets, traits, translated, GearAffixes, RectI};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CardStatus {
    #[default]
    Absent,
    Reading,
    Unknown,
    NoTarget,
    NoMatch,
    // Core, weapon type, aspect and socket marks are independent of affix counts.
    MarkedOnly,
    Matched { hits: usize, total: usize, uncertain: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AffixIssue {
    OcrUnavailable,
    ReadFailed,
    Incomplete,
    NoTarget,

    NoTooltip,
}

impl AffixIssue {
    pub fn message(self) -> &'static str {
        match self {
            Self::OcrUnavailable => "装备词条不可用：PP-OCRv6 启动失败。请确认模型文件存在和 onnxruntime.dll 完整，再重启悬浮层。",
            Self::ReadFailed => "装备提示框读取失败，请移开鼠标后重新悬停。",
            Self::Incomplete => "装备词条读取不完整，请让提示框完整显示后重新悬停。",
            Self::NoTarget => "当前变体没有此部位的装备对照，请检查所选变体。",

            Self::NoTooltip => "未识别到装备提示框，请在背包或仓库里悬停装备并让提示框完整显示。",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Default))]
pub struct AffixView {
    pub slot: String,
    pub title: String,
    pub rows: Vec<RectI>,
    // (affix row rect, prism item SNOs) for every affix we can recognize,
    // independent of whether it is a build target.
    pub prism_rows: Vec<(RectI, &'static [u32])>,
    pub stats: Vec<(usize, String, bool)>, // Row index, normalized name, core selection.
    pub(super) rolls: Vec<comparison::Roll>,
    pub(super) changes: Vec<comparison::Change>,
    pub(super) traits: traits::Observed,
    pub(crate) effect_details: Vec<String>,
    pub(crate) talisman_slot: Option<usize>,
    pub(crate) sockets: sockets::Hints,
    pub weapon_type: Option<WeaponTypeCheck>,
    pub(super) power_line: Option<(u32, RectI)>,
    pub(super) power_target: Option<u32>,
    pub missing: Vec<String>,
    pub unresolved: usize,
    pub total: usize,
    pub card: RectI,
    pub(crate) target_index: usize,
    pub choices: Vec<usize>,
    pub(crate) compare_key: Option<&'static str>,
    pub(super) kind_rect: RectI,
    pub(super) title_rect: RectI,
    pub(super) legendary: bool,
    pub(super) complete: bool,
    pub(super) has_affix_body: bool,
    pub(super) header: RectI,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeaponTypeCheck {
    pub actual: &'static str,
    pub expected: &'static str,
}

impl WeaponTypeCheck {
    pub fn matched(&self) -> bool {
        self.actual == self.expected
    }
}

pub(super) fn paired_effects(focus: &[String], equipped: &[String], guide: Option<&[String]>) -> Vec<String> {
    // A guide row is replaced in place by its reading. Compare each
    // component independently so a seal never hides the main effect
    // and its activation condition stays next to the value.
    let Some(guide) = guide.filter(|g| g.len() == focus.len() && g.len() == equipped.len()) else {
        return focus.iter().map(|s| format!("焦点 · {s}"))
            .chain(equipped.iter().map(|s| format!("已装 · {s}"))).collect();
    };
    let mut lines = Vec::with_capacity(guide.len());
    for ((a, b), target) in focus.iter().zip(equipped).zip(guide) {
        if a == b {
            lines.push(if a == target { a.clone() } else { format!("焦点与已装 · {a}") });
        } else {
            if a != target { lines.push(format!("焦点 · {a}")); }
            if b != target { lines.push(format!("已装 · {b}")); }
        }
    }
    lines
}

impl AffixView {
    // Compare this card with this target. Never count power as an affix.
    pub fn item_power(&self) -> Option<(u32, u32)> {
        Some((self.power_line?.0, self.power_target?))
    }

    pub fn power_matches(&self) -> bool {
        self.item_power().is_some_and(|(actual, target)| actual == target)
    }

    pub fn power_marker(&self, scale: f32) -> Option<RectI> {
        let (_, line) = self.power_line?;
        let gap = (4.0 * scale).ceil() as i32;
        let w = (3.0 * scale).round() as i32;
        let x = line.x - gap - w;
        // A single recommendation stripe denotes exact agreement. Never
        // paint over digits, including in wash mode, or imply a minimum.
        (self.power_matches() && x >= 0 && line.h > 4).then_some(RectI {
            x, y: line.y + 2, w, h: line.h - 4,
        })
    }

    // Only combine evidence for the very same selected gear target.
    pub(crate) fn effect_group(&self, equipped: Option<&Self>, targets: &[GearAffixes]) -> Vec<String> {
        let Some(other) = equipped else { return self.effect_details.clone() };
        let guide = targets.get(self.target_index)
            .filter(|_| self.target_index == other.target_index)
            .and_then(|target| target.effects.as_deref())
            .map(|plan| plan.effects().guide_details());
        paired_effects(&self.effect_details, &other.effect_details, guide.as_deref())
    }

    pub fn missing_is_known(&self) -> bool {
        self.total > 0 && self.unresolved == 0 && self.complete && self.has_affix_body
    }

    pub(super) fn status(&self) -> CardStatus {
        if self.talisman_slot.is_some() {
            return if !self.rows.is_empty() { CardStatus::MarkedOnly }
                else if self.complete { CardStatus::NoMatch } else { CardStatus::Unknown };
        }
        let hits = self.total - self.unresolved - self.missing.len();
        if hits > 0 {
            CardStatus::Matched { hits, total: self.total, uncertain: !self.missing_is_known() }
        } else if !self.rows.is_empty()
            || (self.total == 0 && self.power_matches())
        {
            CardStatus::MarkedOnly
        } else if self.total == 0 {
            // A real target without affix requirements still has a planner card.
            // NoTarget is reserved for a missing slot, with no view to display.
            CardStatus::NoMatch
        } else if self.missing_is_known() {
            CardStatus::NoMatch
        } else {
            CardStatus::Unknown
        }
    }

    pub fn tooltip_header(&self) -> RectI {
        self.header
    }

    pub(crate) fn highlighted_rows(&self) -> impl Iterator<Item = RectI> + '_ {
        self.rows.iter().copied().chain(self.prism_rows.iter().map(|(row, _)| *row))
    }

    pub(super) fn translate(&mut self, offset: (i32, i32)) {
        self.card = translated(self.card, offset);
        self.header = translated(self.header, offset);
        if let Some(line) = &mut self.traits.indestructible { *line = translated(*line, offset); }
        if let Some((_, line)) = &mut self.power_line {
            *line = translated(*line, offset);
        }
        for (row, _) in &mut self.sockets.marks {
            *row = translated(*row, offset);
        }
        for row in &mut self.rows {
            *row = translated(*row, offset);
        }
        for (row, _) in &mut self.prism_rows {
            *row = translated(*row, offset);
        }
    }
}
