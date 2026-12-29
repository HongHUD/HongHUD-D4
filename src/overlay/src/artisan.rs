//! Read the left-side crafting panel independently of equipment tooltips.
use crate::{affix::OcrLine, matcher::RectI, paragon::Frame, ui_layout::Anchor};
use crate::{
    build_data::{BuildData, BuildVariant},
    panel_text,
    scene_symbols::Symbol,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg(test)]
pub(crate) mod replay;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ink {
    Pending,
    Met,
    Ordinary,
    Core,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub rect: RectI,
    pub ink: Ink,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct View {
    pub marks: [Option<Mark>; 16],
}
impl View {
    fn add(&mut self, line: &OcrLine, ink: Ink) {
        let rect = RectI {
            x: line.x,
            y: line.y,
            w: line.w,
            h: line.h,
        };
        if let Some(entry) = self.marks.iter_mut().find(|m| m.is_none()) {
            *entry = Some(Mark { rect, ink });
        }
    }
}

/// A title and a numeric roll may both belong to a tooltip overlapping
/// the vendor. OCR has no concept of the Z order of those two controls.
/// Validate only a would-be highlight when OCR also saw an item-power row.
struct Candidate {
    view: View,
    conflicting_rows: bool,
    card: Option<RectI>,
    #[cfg(test)]
    card_check_us: Option<u128>,
}
impl Candidate {
    fn check(view: View, f: &Frame<'_>, lines: &[OcrLine], enchant: Option<EnchantRows>) -> Self {
        let mut powers = lines
            .iter()
            .filter(|line| {
                line.text.contains("物品强度") && line.text.bytes().any(|c| c.is_ascii_digit())
            })
            .peekable();
        let has_power = powers.peek().is_some();
        let conflicting_rows =
            has_power && enchant.is_some_and(|rows| rows.conflicts(&view, f.height));
        let check = has_power && !conflicting_rows;
        #[cfg(test)]
        let started = check.then(Instant::now);
        let card = check
            .then(|| {
                // Reuse the global locator's paired rails and power glyphs on
                // this client, without inferring a pointer or queueing item OCR.
                let cards = crate::affix_card::CardLocator::default().find_global(
                    f.pixels,
                    (f.width, f.height),
                    -1,
                )?;
                powers.find_map(|line| {
                    let (x, y) = (line.x + line.w / 2, line.y + line.h / 2);
                    [Some(cards.hovered), cards.equipped]
                        .into_iter()
                        .flatten()
                        .find(|r| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y))
                })
            })
            .flatten();
        Self {
            view,
            conflicting_rows,
            card,
            #[cfg(test)]
            card_check_us: started.map(|t| t.elapsed().as_micros()),
        }
    }

    fn verified(self) -> Option<View> {
        (!self.conflicting_rows && self.card.is_none()).then_some(self.view)
    }
}

#[derive(Default)]
struct Gear {
    name: String,
    slot: String,
    paired: bool,
    ordinary: Vec<(String, bool)>,
    recipes: Vec<(String, String)>,
    master: Option<MasterTarget>,
}

// The masterwork belongs to the original mod, not to every instance of
// its translated label. Even a hidden temper or a transfigured affix can
// have the same name. Count possible owners before filtering visible rows.
struct MasterTarget {
    key: String,
    label: String,
    label_unique: Option<bool>,
}
impl MasterTarget {
    fn new(build: &BuildData, mods: &[serde_json::Value], key: &str, label: String) -> Self {
        let mut label_unique = Some(true);
        for other in mods.iter().filter(|other| other["name"] != key) {
            let other = other["name"]
                .as_str()
                .and_then(|key| build.gear_mods[key]["label"].as_str())
                .map(words)
                .filter(|text| !text.is_empty());
            match other {
                Some(other) if other == label => {
                    label_unique = Some(false);
                    break;
                }
                None => label_unique = None,
                _ => {}
            }
        }
        Self {
            key: key.to_owned(),
            label,
            label_unique,
        }
    }

    fn matches_label(&self, label: &str) -> bool {
        !self.key.is_empty() && self.label_unique == Some(true) && self.label == label
    }
}
#[derive(Default)]
pub(crate) struct Plan {
    gear: Vec<Gear>,
}

fn words(text: &str) -> String {
    text.chars().filter(|c| c.is_alphabetic()).collect()
}
fn label_name(text: &str) -> String {
    words(text)
        .trim_start_matches("已精造")
        .trim_start_matches("已回火")
        .trim_end_matches("已精造")
        .trim_end_matches("已回火")
        .to_owned()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Panel {
    Recipes,
    Temper,
    Master,
    Enchant,
}
impl Panel {
    fn confirmed(sheet: Sheet, lines: &[OcrLine], height: usize) -> Option<Self> {
        Self::identify(lines, height).filter(|&p| (p == Self::Recipes) == (sheet == Sheet::Recipes))
    }

    fn identify(lines: &[OcrLine], height: usize) -> Option<Self> {
        let at = |name: &str, x: i32, y: i32, dx: i32, dy: i32| {
            lines.iter().any(|line| {
                let cx = (line.x + line.w / 2) * 1440 / height as i32;
                let cy = (line.y + line.h / 2) * 1440 / height as i32;
                (cx - x).abs() <= dx && (cy - y).abs() <= dy && line.text.trim() == name
            })
        };
        if at("回火配方", 464, 174, 62, 28) && at("关闭", 464, 1256, 55, 35) {
            return Some(Self::Recipes);
        }
        let smith = at("铁匠", 464, 136, 70, 35);
        let occult = at("秘术师", 464, 136, 70, 35);
        if smith == occult {
            return None;
        }
        let tab = |title| at(title, 108, 213, 78, 27);
        let options = [
            (smith && tab("回火"), Self::Temper),
            (smith && tab("精造"), Self::Master),
            (occult && (tab("附魔") || tab("附魔物品")), Self::Enchant),
        ];
        let mut found = options
            .into_iter()
            .filter_map(|(hit, id)| hit.then_some(id));
        let page = found.next()?;
        found.next().is_none().then_some(page)
    }
}
// Crafting_EnchantItems rotates the atlas arrow 90 degrees between the
// existing affix and the replacement radio buttons. The final confirmation
// button uses the same words as the action, so it is never a start marker.
fn down_arrow(f: &Frame<'_>, after: i32, before: i32) -> Option<i32> {
    static ART: std::sync::LazyLock<[u8; 15 * 25]> = std::sync::LazyLock::new(|| {
        let data = crate::scene_symbols::bytes("scene-3751650975").expect("enchant arrow");
        let sprite =
            image::imageops::rotate90(&image::load_from_memory(data).unwrap().into_rgba8());
        std::array::from_fn(|i| {
            let x = (i % 15) as u32 * 50 / 15 + 5;
            let y = (i / 15) as u32 * 96 / 25 + 5;
            let [r, _, _, a] = sprite.get_pixel(x, y).0;
            ((r as u32 * a as u32) / 255) as u8
        })
    });
    if !crate::ui_layout::valid(f) {
        return None;
    }
    let scale = |n: i32| (n * f.height as i32 / 1440).max(1);
    let end = before.min(f.height as i32);
    let left = scale(342);
    let right = scale(586).min(f.width as i32);
    let gold = |x: i32, y: i32| {
        let p = &f.pixels[4 * (y as usize * f.width + x as usize)..];
        p[2] > 162
            && p[1] > 130
            && (12..=54).contains(&p[2].saturating_sub(p[1]))
            && (13..=60).contains(&p[1].saturating_sub(p[0]))
    };
    let mut hit: Option<i32> = None;
    let mut attempts = 0;
    for y in (after.max(0)..end).step_by(scale(3) as usize) {
        let mut x = left;
        while x < right {
            if !gold(x, y) {
                x += 1;
                continue;
            }
            let l = x;
            while x < right && gold(x, y) {
                x += 1;
            }
            let width = x - l;
            if width < scale(13) || width > scale(64) || l == left || x == right {
                continue;
            }
            let center = (l + x) / 2;
            let (mut top, mut bottom) = (y, y);
            while top > after.max(0) && gold(center, top - 1) {
                top -= 1;
            }
            while bottom + 1 < end && gold(center, bottom + 1) {
                bottom += 1;
            }
            let height = bottom - top + 1;
            if height * 10 < width * 17 || height * 10 > width * 22 {
                continue;
            }
            attempts += 1;
            if attempts > 80 {
                return None;
            }
            let sample = std::array::from_fn::<_, { 15 * 25 }, _>(|i| {
                let u = l + ((i % 15) as i32 * 2 + 1) * width / 30;
                let v = top + ((i / 15) as i32 * 2 + 1) * height / 50;
                u8::from(gold(u, v)) * 255
            });
            if crate::ui_layout::correlation(&*ART, &sample).is_some_and(|s| s >= 0.83) {
                if hit.is_some_and(|v| v.abs_diff(bottom) > scale(4) as u32) {
                    return None;
                }
                hit = Some(bottom);
            }
        }
    }
    hit
}

#[derive(Clone, Copy)]
enum EnchantRows {
    Current { top: i32, bottom: i32 },
    Choices { top: i32, bottom: i32 },
}
impl EnchantRows {
    // Crafting_EnchantItems (1762937) lays out Affix_Entry_1..4 in a
    // vertical stack. Each has a radio button and one Affix_Name column.
    // A second column beside a row cannot establish another choice, even
    // if its letters happen to match the same guide. The replacement modal
    // has its own stack and is not part of this check.
    fn conflicts(self, view: &View, height: usize) -> bool {
        if !matches!(self, Self::Current { .. }) {
            return false;
        }
        // Affix_Name wraps within a 300-unit text block. A long label can
        // produce several lines of OCR, so line count alone is insufficient.
        const NAME_WIDTH: i32 = 300;
        let mut entries = view.marks.iter().flatten();
        let Some(first) = entries.next() else {
            return false;
        };
        let (left, right) = entries.fold(
            (first.rect.x, first.rect.x + first.rect.w),
            |(left, right), m| (left.min(m.rect.x), right.max(m.rect.x + m.rect.w)),
        );
        if (right - left) * 1200 <= NAME_WIDTH * height as i32 {
            return false;
        }
        const CURRENT_ENTRIES: usize = 4;
        if view.marks[CURRENT_ENTRIES].is_some() {
            return true;
        }
        let mut marks = view.marks.iter().flatten();
        while let Some(mark) = marks.next() {
            let a = mark.rect;
            if marks.clone().any(|other| {
                let b = other.rect;
                (a.x + a.w <= b.x || b.x + b.w <= a.x) && a.y < b.y + b.h && b.y < a.y + a.h
            }) {
                return true;
            }
        }
        false
    }

    fn read(f: &Frame<'_>, lines: &[OcrLine]) -> Option<Self> {
        let inside = |row: &&OcrLine| (238..=1190).contains(&(row.y * 1440 / f.height as i32));
        let mut title = None;
        let mut current = None;
        let mut no_change = None;
        let mut button = None;
        for line in lines.iter().filter(inside) {
            let field = match words(&line.text).as_str() {
                "可能出现的词缀" | "附魔完成" => return None,
                "选择词缀" => &mut title,
                "待替换的词缀" | "选择一个要替换的词缀" | "选择要替换的词缀" | "要替换的词缀" => {
                    &mut current
                }
                "无变化" | "无变化材料不会被返还" => &mut no_change,
                "替换词缀" => &mut button,
                _ => continue,
            };
            if field.replace(line).is_some() {
                return None;
            }
        }
        let mut end = 1190 * f.height as i32 / 1440;
        if let Some(row) = button {
            end = end.min(row.y);
        }
        if let Some(row) = no_change {
            end = end.min(row.y);
        }
        if let Some(title) = title {
            let top = title.y + title.h;
            if top >= end {
                return None;
            }
            if let Some(arrow) = down_arrow(f, top, end) {
                return Some(Self::Choices {
                    top: arrow + 1,
                    bottom: end,
                });
            }
            // Without the separator, accept only the two explicit numeric
            // alternatives immediately before the non-refundable option.
            no_change?;
            let mut options = lines
                .iter()
                .filter(|l| {
                    l.y >= top
                        && l.y + l.h <= end
                        && l.text.chars().any(|c| c.is_ascii_digit())
                        && words(&l.text).chars().count() >= 2
                })
                .collect::<Vec<_>>();
            options.sort_by_key(|l| l.y);
            let [_, a, b] = options.as_slice() else {
                return None;
            };
            if a.y + a.h >= b.y || (a.x - b.x).abs() * 1440 > f.height as i32 * 60 {
                return None;
            }
            return Some(Self::Choices {
                top: a.y,
                bottom: end,
            });
        }
        if no_change.is_some() {
            return None;
        }
        let current = current?;
        Some(Self::Current {
            top: current.y + current.h,
            bottom: end,
        })
    }
    fn ink(self, line: &OcrLine, core: bool) -> Option<Ink> {
        let (top, bottom, ink) = match self {
            Self::Current { top, bottom } => (top, bottom, Ink::Pending),
            Self::Choices { top, bottom } => {
                (top, bottom, if core { Ink::Core } else { Ink::Ordinary })
            }
        };
        (line.y >= top && line.y + line.h <= bottom).then_some(ink)
    }
}

impl Plan {
    pub fn new(build: &BuildData, variant: &BuildVariant) -> Self {
        let mut plan = Self::default();
        if build.source.as_ref().map(|s| s.version) != Some(1) {
            return plan;
        }
        for (index, target) in variant.gear_affixes.iter().enumerate() {
            let Some((source, item)) = variant.gear_source(index) else {
                continue;
            };
            let Some(mods) = item["mods"].as_array() else {
                continue;
            };
            let paired = matches!(source, "9" | "10")
                || matches!(
                    (build.class_name.as_str(), source),
                    ("Barbarian", "6" | "13") | ("Rogue", "12" | "13")
                );
            let mut gear = Gear {
                name: words(&target.name),
                slot: target.slot.clone(),
                paired,
                ..Default::default()
            };
            // Only a single explicit critLevel=1 is the designated masterwork.
            // Quality, transfiguration and greater affixes alone prove nothing.
            let count = mods
                .iter()
                .filter(|m| !m["critLevel"].is_null() && m["critLevel"] != 0)
                .count();
            for m in mods {
                let Some(key) = m["name"].as_str() else {
                    continue;
                };
                let row = &build.gear_mods[key];
                let Some(raw) = row["label"].as_str() else {
                    continue;
                };
                let label = words(raw);
                if label.chars().count() < 2 {
                    continue;
                }
                let tempered = row["tempered"] == true;
                let configured = if tempered {
                    format!("{raw}（回火）")
                } else {
                    raw.to_owned()
                };
                if !target.labels.contains(&configured) {
                    continue;
                }
                let master = count == 1 && m["critLevel"] == 1;
                if mods.iter().filter(|row| row["name"] == key).count() != 1
                    || key.starts_with("X2_Transfiguration_")
                {
                    continue;
                }
                if tempered {
                    let has = |field: &str, kind: &str| {
                        row[field]
                            .as_array()
                            .is_some_and(|a| a.iter().any(|v| v == kind))
                    };
                    if !item["itemType"]
                        .as_str()
                        .is_some_and(|item| has("itemType", item))
                        || !(has("charType", &build.class_name) || has("charType", "Generic"))
                    {
                        continue;
                    }
                    if let Some(group) = row["groupName"].as_str().filter(|s| !s.is_empty()) {
                        gear.recipes.push((words(group), label.clone()));
                    }
                } else if row["tempered"] == false {
                    gear.ordinary.push((label.clone(), false));
                } else {
                    continue;
                }
                if master {
                    gear.master = Some(MasterTarget::new(build, mods, key, label));
                }
            }
            if !gear.recipes.is_empty() || !gear.ordinary.is_empty() || gear.master.is_some() {
                plan.gear.push(gear);
            }
        }
        plan.apply_core(&build.core_affixes);
        plan
    }

    fn apply_core(&mut self, core: &[String]) -> bool {
        let labels: Vec<_> = core.iter().map(|name| words(name)).collect();
        let mut changed = false;
        for gear in &mut self.gear {
            for (label, selected) in &mut gear.ordinary {
                let next = labels.contains(label);
                changed |= *selected != next;
                *selected = next;
            }
        }
        changed
    }
    fn single_gear(&self, lines: &[OcrLine], height: usize) -> Option<&Gear> {
        // Only an item name or a full type line inside the current panel
        // identifies a slot. Never infer a ring or hand from a desired roll.
        let mut candidates = self.gear.iter().filter(|gear| {
            lines.iter().any(|line| {
                let y = line.y * 1440 / height as i32;
                if !(250..=720).contains(&y) {
                    return false;
                }
                let name = words(&line.text);
                let kind = [
                    "先祖神话暗金",
                    "先祖暗金",
                    "先祖传奇",
                    "先祖稀有",
                    "远古神话暗金",
                    "神话暗金",
                    "远古暗金",
                    "暗金",
                    "远古传奇",
                    "传奇",
                    "稀有",
                    "魔法",
                    "普通",
                ]
                .into_iter()
                .find_map(|prefix| name.strip_prefix(prefix))
                .unwrap_or(&name);
                if gear.paired {
                    return matches!(kind, "戒指一" | "戒指二") && gear.slot == kind;
                }
                (!gear.name.is_empty() && name == gear.name) || gear.slot == kind
            })
        });
        let gear = candidates.next()?;
        candidates.next().is_none().then_some(gear)
    }
    #[cfg(test)]
    fn read(&self, f: &Frame<'_>, lines: &[OcrLine]) -> Option<View> {
        self.read_panel(f, lines, Panel::identify(lines, f.height)?)?
            .verified()
    }

    fn read_panel(&self, f: &Frame<'_>, lines: &[OcrLine], panel: Panel) -> Option<Candidate> {
        let mut view = View::default();
        let body = |l: &OcrLine| (238..=1190).contains(&(l.y * 1440 / f.height as i32));
        let selected = if panel == Panel::Recipes {
            None
        } else {
            Some(self.single_gear(lines, f.height)?)
        };
        let enchant = if panel == Panel::Enchant {
            Some(EnchantRows::read(f, lines)?)
        } else {
            None
        };
        for line in lines.iter().filter(|l| body(l)) {
            let label = label_name(&line.text);
            if label.chars().count() < 2 {
                continue;
            }
            let roll = line.text.chars().any(|c| c.is_ascii_digit());
            let confirmed =
                |tag: &str| line.text.trim().starts_with(tag) || line.text.trim().ends_with(tag);
            match panel {
                Panel::Recipes | Panel::Temper => {
                    let recipe = |gear: &Gear| {
                        gear.recipes.iter().any(|(group, name)| {
                            if group == &label {
                                return true;
                            }
                            if name != &label || !roll {
                                return false;
                            }
                            if panel == Panel::Recipes {
                                // Require a complete numeric recipe row. A similar
                                // word in the header or tooltip cannot authorize it.
                                let row = line.text.replace(' ', "");
                                if !row.contains('[')
                                    || !row.contains(']')
                                    || !(162..=315).contains(&(line.x * 1440 / f.height as i32))
                                {
                                    return false;
                                }
                            }
                            true
                        })
                    };
                    if selected.map_or_else(|| self.gear.iter().any(recipe), recipe) {
                        if lines
                            .iter()
                            .filter(|l| body(l) && label_name(&l.text) == label)
                            .count()
                            != 1
                        {
                            continue;
                        }
                        view.add(
                            line,
                            if panel == Panel::Temper && confirmed("已回火") {
                                Ink::Met
                            } else {
                                Ink::Pending
                            },
                        );
                    }
                }
                Panel::Master => {
                    if !roll || !selected?.master.as_ref()?.matches_label(&label) {
                        continue;
                    }
                    if lines
                        .iter()
                        .filter(|l| body(l) && label_name(&l.text) == label)
                        .count()
                        != 1
                    {
                        continue;
                    }
                    let met = confirmed("已精造") || master_icon(f, line);
                    view.add(line, if met { Ink::Met } else { Ink::Pending });
                }
                Panel::Enchant => {
                    if !roll {
                        continue;
                    }
                    let Some((_, core)) =
                        selected?.ordinary.iter().find(|(name, _)| *name == label)
                    else {
                        continue;
                    };
                    if let Some(ink) = enchant?.ink(line, *core) {
                        view.add(line, ink);
                    }
                }
            }
        }
        view.marks[0]
            .is_some()
            .then(|| Candidate::check(view, f, lines, enchant))
    }
}

fn master_icon(f: &Frame<'_>, line: &OcrLine) -> bool {
    static ICONS: std::sync::LazyLock<Vec<Symbol>> = std::sync::LazyLock::new(|| {
        ["card-masterwork", "card-enhanced"]
            .into_iter()
            .filter_map(|k| Symbol::filtered(k, 0.87, 32, 24))
            .collect()
    });
    let s = f.height as f32 / 1440.;
    let (x, y) = (line.x as f32 / s, (line.y as f32 + line.h as f32 / 2.) / s);
    ICONS.iter().any(|art| {
        [18., 23., 28.].into_iter().any(|size| {
            [16., 23., 30.]
                .into_iter()
                .any(|gap| art.score(f, Anchor::Left, x - gap, y, size) > 0.88)
        })
    })
}

fn region(f: &Frame<'_>) -> Option<RectI> {
    // Do not feed the adjoining inventory to OCR. Keep the old sampling
    // inset (22 units inside the 780-unit panel, 122 above the bottom).
    let px = |units: i32| (units * f.height as i32 + 600) / 1200;
    let (right, bottom) = (px(780 - 22), px(1200 - 122));
    if right > f.width as i32 || bottom > f.height as i32 || right < 1 || bottom < 1 {
        return None;
    }
    Some(RectI {
        x: 0,
        y: 0,
        w: right,
        h: bottom,
    })
}
/// An inexpensive admission test only. Two full OCR labels are still
/// required before any mark can be published. The crafting modal and
/// vendor sheet have different title strips and active controls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sheet {
    Recipes,
    Vendor,
}
#[cfg(test)]
pub(crate) fn replay_sheet(f: &Frame<'_>) -> Option<String> {
    sheet(f).map(|v| format!("{v:?}"))
}
fn sheet(f: &Frame<'_>) -> Option<Sheet> {
    if !crate::ui_layout::valid(f) || region(f).is_none() {
        return None;
    }
    // CraftingContainer (334274), header centred in a 780-unit side panel.
    // Probe a short vertical range: text and transient highlights can cover
    // a row. This only schedules OCR; two labels still authorize a panel.
    let rgb = |x: i32, y: i32| {
        let scale = |u: i32| ((2 * u + 1) * f.height as i32).div_euclid(2400) as usize;
        let offset = 4 * (scale(y) * f.width + scale(x));
        let Some(b) = f.pixels.get(offset..offset + 3) else {
            return [0; 3];
        };
        [b[2] as i32, b[1] as i32, b[0] as i32]
    };
    let red = |x, y| {
        let [r, g, b] = rgb(x, y);
        r > 64 && r > g + 40 && r > b + 40
    };
    let stripe = |center: i32| {
        (-3..=3)
            .step_by(3)
            .filter(|dy| {
                [-256, -192, -114, 111, 193, 247]
                    .into_iter()
                    .filter(|&dx| {
                        let [r, g, b] = rgb(390 + dx, center + dy);
                        g >= 110 && (r - g).abs() < 25 && (b - g).abs() < 25
                    })
                    .count()
                    >= 5
            })
            .count()
            >= 2
    };
    if stripe(145)
        && [-52, -39, 38, 53]
            .into_iter()
            .filter(|&dx| red(390 + dx, 1040))
            .count()
            >= 3
    {
        return Some(Sheet::Recipes);
    }
    // Crafter_Nav_tabs (990 high) is centered between wrapper insets
    // 70 / 70 and a 40-unit footer. The title probe is relative to its top.
    const TOP: i32 = 70 + (1200 - 2 * 70 - 40 - 990) / 2;
    if !stripe(TOP + 28)
        || ![125, 292, 483, 643]
            .into_iter()
            .all(|x| rgb(x, TOP + 60)[1] < 100)
    {
        return None;
    }
    let active = (350..740)
        .step_by(5)
        .filter(|&x| red(x, TOP + 83) || red(x, TOP + 102))
        .count();
    if active < 5 {
        return None;
    }
    // Storage also has a white title strip and red tabs. The crafting
    // navigation additionally has a light action label to their left.
    // Look for separated strokes across several rows in the 56-unit strip.
    let label = (TOP + 78..=TOP + 108)
        .step_by(3)
        .filter(|&y| {
            let mut ink = 0;
            let mut transitions = 0;
            let mut last = false;
            for x in (32..212).step_by(2) {
                let [r, g, b] = rgb(x, y);
                let lit = g >= 132 && (r - g).abs() < 40 && (b - g).abs() < 45;
                transitions += usize::from(lit && !last);
                last = lit;
                ink += usize::from(lit);
            }
            transitions >= 2 && (3..=68).contains(&ink)
        })
        .take(3)
        .count();
    (label == 3).then_some(Sheet::Vendor)
}

struct Stamp {
    size: (usize, usize),
    sheet: Sheet,
    pixels: Vec<u8>,
}
impl Stamp {
    fn samples<'a>(f: &'a Frame<'_>) -> impl Iterator<Item = u8> + 'a {
        // Keep high contrast text and selection evidence. A breathing glow
        // around the drop target or the blacksmith behind the sheet is noise.
        (115..1200).step_by(5).flat_map(move |y| {
            (53..872).step_by(5).map(move |x| {
                let [r, g, b] = Anchor::Left.rgb(f, x, y);
                if g >= 115 || b >= 140 {
                    2
                } else if r > 85 && r.saturating_sub(g) > 48 {
                    1
                } else {
                    0
                }
            })
        })
    }
    fn new(f: &Frame<'_>, sheet: Sheet) -> Self {
        Self {
            size: (f.width, f.height),
            sheet,
            pixels: Self::samples(f).collect(),
        }
    }
    fn agrees(&self, f: &Frame<'_>, sheet: Sheet) -> bool {
        self.size == (f.width, f.height)
            && self.sheet == sheet
            && Self::samples(f)
                .zip(&self.pixels)
                .filter(|(v, old)| v != *old)
                .take(10)
                .count()
                < 10
    }
}

/// Poll replies even if WGC has not delivered another frame. A worker may
/// finish after a switch, scroll, tooltip or lost focus. Its ticket expires
/// with the old sheet; the next job never queues behind another crop.
pub(crate) struct Reader {
    engine: Arc<panel_text::Engine>,
    text: panel_text::Reader,
    stamp: Option<Stamp>,
    due: Option<Instant>,
    view: Option<View>,
}
impl Reader {
    pub fn new(engine: Arc<panel_text::Engine>) -> Self {
        Self {
            engine,
            text: Default::default(),
            stamp: None,
            due: None,
            view: None,
        }
    }
    pub fn clear(&mut self) {
        if self.stamp.take().is_some() {
            self.text.clear();
        }
        self.view = None;
        self.due = None;
    }

    /// A selection edit can leave the vendor sheet byte-for-byte unchanged.
    /// Revoke its pending read and published colors before polling any reply.
    pub(crate) fn refresh_core(&mut self, plan: &mut Plan, core: &[String]) {
        if plan.apply_core(core) {
            self.clear();
        }
    }

    pub fn update(
        &mut self,
        plan: &Plan,
        f: &Frame<'_>,
        active: bool,
        fresh: bool,
        now: Instant,
    ) -> Option<View> {
        if !active || plan.gear.is_empty() {
            self.clear();
            return None;
        }
        if fresh || self.stamp.is_none() {
            let Some(kind) = sheet(f) else {
                self.clear();
                return None;
            };
            if !self.stamp.as_ref().is_some_and(|s| s.agrees(f, kind)) {
                self.clear();
                self.stamp = Some(Stamp::new(f, kind));
                self.due = Some(now + Duration::from_millis(42));
            }
        }
        if let Some(reply) = self.text.poll() {
            self.view = reply.and_then(|lines| {
                let panel = Panel::confirmed(self.stamp.as_ref()?.sheet, &lines, f.height)?;
                plan.read_panel(f, &lines, panel)?.verified()
            });
        }
        if self.due.is_some_and(|t| now >= t) && self.text.submit(&self.engine, f, region(f)?) {
            self.due = None;
        }
        self.view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{native_ocr::OcrWorker, panel_text::copy};
    use std::path::{Path, PathBuf};
    fn sample(name: &str) -> image::RgbaImage {
        let mut img = image::open(format!("../../test/fixtures/{name}.png"))
            .unwrap()
            .to_rgba8();
        for p in img.pixels_mut() {
            p.0.swap(0, 2);
        }
        img
    }
    fn frame(img: &image::RgbaImage) -> Frame<'_> {
        Frame {
            pixels: img.as_raw(),
            width: img.width() as usize,
            height: img.height() as usize,
        }
    }
    fn row(text: &str, x: i32, y: i32) -> OcrLine {
        OcrLine {
            text: text.to_owned(),
            x,
            y,
            w: text.chars().count() as i32 * 24,
            h: 28,
        }
    }
    fn plan() -> Plan {
        Plan {
            gear: vec![Gear {
                name: "目标头盔".into(),
                slot: "头盔".into(),
                paired: false,
                ordinary: vec![("生命上限".into(), false), ("护甲值".into(), true)],
                recipes: vec![("老练持久".into(), "生命上限".into())],
                master: Some(MasterTarget {
                    key: "S04_Armor".into(),
                    label: "护甲值".into(),
                    label_unique: Some(true),
                }),
            }],
        }
    }
    #[test]
    fn core_edits_revoke_pending_and_published_crafting_colors_only_when_needed() {
        let mut reader = Reader::new(panel_text::Engine::new(Path::new("")));
        let mut current = plan();
        let due = Instant::now();
        reader.due = Some(due);
        reader.refresh_core(&mut current, &["力量".into(), "护甲值".into()]);
        assert_eq!(reader.due, Some(due));

        let selected = ["生命上限".to_owned()];
        reader.refresh_core(&mut current, &selected);
        assert!(reader.due.is_none());
        let gear = &current.gear[0];
        assert_eq!(
            gear.ordinary,
            [("生命上限".to_owned(), true), ("护甲值".to_owned(), false)]
        );
        assert!(gear.master.as_ref().unwrap().matches_label("护甲值"));
        assert_eq!(
            gear.recipes,
            [("老练持久".to_owned(), "生命上限".to_owned())]
        );

        reader.view = Some(View::default());
        reader.refresh_core(&mut current, &selected);
        assert!(reader.view.is_some());
        reader.refresh_core(&mut current, &[]);
        assert!(reader.view.is_none());
        assert!(current.gear[0].ordinary.iter().all(|(_, core)| !*core));
    }

    #[test]
    fn left_vendor_and_scroll_are_independent_of_right_bag_and_clear_on_change() {
        for (name, s) in [
            ("temper/temper-defense", Sheet::Recipes),
            ("temper/temper-scrolled", Sheet::Recipes),
            ("temper/temper-empty", Sheet::Vendor),
            ("temper/smith-upgrade", Sheet::Vendor),
        ] {
            let img = sample(name);
            for (w, h) in [(1280, 720), (1920, 1080), (2560, 1351), (3440, 1440)] {
                let resized = crate::ui_layout::scaled_panel(&img, Anchor::Left, w, h);
                assert_eq!(sheet(&frame(&resized)), Some(s), "{name} {w}x{h}");
            }
        }
        let first = sample("temper/temper-defense");
        let next = sample("temper/temper-scrolled");
        let stamp = Stamp::new(&frame(&first), Sheet::Recipes);
        assert!(stamp.agrees(&frame(&first), Sheet::Recipes));
        assert!(!stamp.agrees(&frame(&next), Sheet::Recipes));
        let mut reader = Reader::new(panel_text::Engine::new(Path::new("")));
        reader.stamp = Some(stamp);
        reader.view = Some(View::default());
        let p = plan();
        assert!(reader
            .update(&p, &frame(&next), true, true, Instant::now())
            .is_none());
        reader.view = Some(View::default());
        assert!(reader
            .update(&p, &frame(&next), false, false, Instant::now())
            .is_none());
        assert!(reader.stamp.is_none());
    }
    #[test]
    fn enchanter_distinguishes_current_candidate_and_non_target_labels() {
        let img = image::RgbaImage::new(2560, 1440);
        let mut rows = vec![
            row("秘术师", 420, 115),
            row("附魔", 52, 201),
            row("先祖传奇头盔", 340, 302),
            row("+50生命上限", 205, 446),
            row("选择词缀", 320, 343),
            row("+40生命上限", 205, 859),
            row("+50护甲值", 205, 910),
            row("无变化", 205, 970),
        ];
        let p = plan();
        let v = p.read(&frame(&img), &rows).unwrap();
        let marks: Vec<_> = v
            .marks
            .into_iter()
            .flatten()
            .map(|m| (m.rect.y, m.ink))
            .collect();
        assert_eq!(marks, [(859, Ink::Ordinary), (910, Ink::Core)]);
        let mut current = rows[..5].to_vec();
        current[4] = row("选择一个要替换的词缀", 240, 352);
        current.push(row("替换词缀", 320, 1000));
        assert_eq!(
            p.read(&frame(&img), &current).unwrap().marks[0]
                .unwrap()
                .ink,
            Ink::Pending
        );
        current.push(row("可能出现的词缀", 340, 622));
        assert!(p.read(&frame(&img), &current).is_none());
        current.remove(4);
        current.pop();
        assert!(p.read(&frame(&img), &current).is_none());
        let mut modal = rows.clone();
        modal.pop();
        assert!(p.read(&frame(&img), &modal).is_none());
        let sprite =
            image::load_from_memory(crate::scene_symbols::bytes("scene-3751650975").unwrap())
                .unwrap()
                .into_rgba8();
        let mut with_arrow = img.clone();
        let mut down = image::imageops::rotate90(&sprite);
        for p in down.pixels_mut() {
            p.0.swap(0, 2);
        }
        image::imageops::overlay(&mut with_arrow, &down, 435, 632);
        assert!(down_arrow(&frame(&with_arrow), 371, 1000).is_some());
        assert_eq!(p.read(&frame(&with_arrow), &modal), Some(v));
        modal.push(row("+2最大怒气", 205, 977));
        assert_eq!(p.read(&frame(&with_arrow), &modal), Some(v));
        for kind in ["传奇胸甲", "传奇戒指", "传奇头盔附魔"] {
            rows[2].text = kind.into();
            assert!(p.read(&frame(&img), &rows).is_none());
        }
        rows[2].text = "传奇头盔".into();
        rows[0].text = "铁匠".into();
        assert!(p.read(&frame(&img), &rows).is_none());
    }
    #[test]
    fn temper_and_masterwork_require_unique_exact_targets_and_proof_of_completion() {
        let img = image::RgbaImage::new(2560, 1440);
        let p = plan();
        for (title, key, tag) in [("精造", "护甲值", "已精造"), ("回火", "生命上限", "已回火")]
        {
            let mut rows = vec![
                row("铁匠", 420, 115),
                row(title, 52, 201),
                row("先祖传奇头盔", 340, 302),
                row(&format!("+50{key}"), 205, 450),
                row("+4生命", 205, 520),
            ];
            let read = |lines: &[OcrLine]| {
                p.read(&frame(&img), lines)
                    .and_then(|v| v.marks[0])
                    .map(|m| m.ink)
            };
            assert_eq!(read(&rows), Some(Ink::Pending));
            rows[3].text.push_str(tag);
            assert_eq!(read(&rows), Some(Ink::Met));
            rows.push(row(&format!("+3{key}"), 205, 800));
            assert!(read(&rows).is_none());
            rows.remove(3);
            rows[1].text = "分解".into();
            assert!(read(&rows).is_none());
        }
    }
    fn exported(name: &str) -> Plan {
        let path = PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap()).join(name);
        let sel: crate::desktop_session::Selection =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        sel.build.validate_selection(sel.variant).unwrap();
        let b = sel.build.with_item_power();
        Plan::new(&b, &b.variants[sel.variant])
    }
    #[test]
    #[ignore = "needs packaged ONNX Runtime and D4_IMPORT_EXPORT"]
    fn read_real_crafting_panels() {
        let mut worker = OcrWorker::start_paragon(Path::new("../../data/assets/ocr")).unwrap();
        let armor = exported("25BM-5.json");
        let life = exported("25Cq-4.json");
        let helm = armor.gear.iter().find(|g| g.slot == "头盔").unwrap();
        assert!(helm.master.as_ref().unwrap().matches_label("点全元素抗性"));
        assert!(helm
            .recipes
            .iter()
            .any(|(group, name)| group == "老练持久" && name == "护甲值"));
        assert!(armor
            .single_gear(&[row("传奇戒指", 350, 305)], 1440)
            .is_none());
        assert!(armor
            .single_gear(&[row("传奇剑", 350, 305)], 1440)
            .is_none());
        for (name, expected) in [
            ("temper/temper-defense", Some(Panel::Recipes)),
            ("temper/temper-scrolled", Some(Panel::Recipes)),
            ("temper/temper-empty", Some(Panel::Temper)),
            ("temper/smith-upgrade", Some(Panel::Master)),
            ("blacksmith-salvage", None),
        ] {
            let img = sample(name);
            let f = frame(&img);
            let rect = region(&f).unwrap();
            let rows = worker
                .read_crop(rect, f.height, &copy(&f, rect), false)
                .unwrap()
                .unwrap()
                .lines;
            assert_eq!(Panel::identify(&rows, f.height), expected, "{name}");
            for (p, y) in [(&armor, 446), (&life, 345)] {
                let result = p.read(&f, &rows);
                if expected == Some(Panel::Recipes) {
                    let marks = result.unwrap().marks;
                    assert_eq!(marks.iter().flatten().count(), 1);
                    let m = marks[0].unwrap();
                    assert_eq!(m.ink, Ink::Pending);
                    let y = y - if name.ends_with("scrolled") { 96 } else { 0 };
                    assert!((m.rect.y - y).abs() <= 4, "{name} {m:?}");
                } else {
                    assert!(result.is_none(), "{name}");
                }
            }
        }
    }
}
