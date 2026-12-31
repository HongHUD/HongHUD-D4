//! Identify a tooltip and the compatible guide slots from its header and item power.
use super::{
    letters, mark_row, sockets, traits, AffixIssue, AffixView, GearAffixes, Line, RectI,
    WeaponTypeCheck,
};

#[derive(PartialEq, Eq)]
pub(super) enum WeaponSlot {
    OffHand,
    TwoHandedBlunt,
    TwoHandedBlade,
    TwoHandedStaff,
    Ranged,
    OneHanded,
}

const RARITIES: [&str; 7] = ["传奇", "暗金", "稀有", "魔法", "普通", "神话", "先祖"];

pub(super) fn weapon_type(kind: &str) -> Option<(&'static str, WeaponSlot)> {
    let Some((rarity, text)) = RARITIES
        .into_iter()
        .find_map(|grade| kind.split_once(grade).map(|(_, text)| (grade, text)))
    else {
        return weapon_name(kind);
    };
    // Low-resolution headings can lose the parentheses around the damage
    // class. Require the complete weapon name, including the hand count.
    let text = text.strip_suffix("劈砍").or_else(|| text.strip_suffix("钝击")).unwrap_or(text);
    if let Some(weapon) = weapon_name(text) {
        return Some(weapon);
    }
    // After an intact ancestral or mythic prefix, one glyph of the next
    // rarity can be damaged. Never fuzzy-match a weapon or strip arbitrary
    // characters: 双手剑 must remain distinct from 剑.
    if !matches!(rarity, "先祖" | "神话") { return None; }
    let mut chars = text.chars();
    let (a, b) = (chars.next()?, chars.next()?);
    if a != '暗' && b != '金' && a != '传' && b != '奇' {
        return None;
    }
    weapon_name(chars.as_str())
}

fn weapon_name(kind: &str) -> Option<(&'static str, WeaponSlot)> {
    use WeaponSlot::*;

    let (name, slot) = match kind.strip_prefix("单手").unwrap_or(kind) {
        "聚能器" | "法器" => ("聚能器", OffHand),
        "盾牌" | "盾" => ("盾牌", OffHand),
        "图腾" => ("图腾", OffHand),
        "双手钉锤" | "双手锤" => ("双手钉锤", TwoHandedBlunt),
        "双手剑" => ("双手剑", TwoHandedBlade),
        "双手斧" => ("双手斧", TwoHandedBlade),
        "双手镰刀" => ("双手镰刀", TwoHandedBlade),
        "长柄武器" => ("长柄武器", TwoHandedBlade),
        "剑刃戟" => ("剑刃戟", TwoHandedBlade),
        "法杖" | "杖" => ("法杖", TwoHandedStaff),
        "长杖" => ("长杖", TwoHandedStaff),
        "弓" => ("弓", Ranged),
        "弩" => ("弩", Ranged),
        "剑" => ("剑", OneHanded),
        "斧" => ("斧", OneHanded),
        "锤" | "钉锤" => ("钉锤", OneHanded),
        "匕首" => ("匕首", OneHanded),
        "镰刀" => ("镰刀", OneHanded),
        "连枷" => ("连枷", OneHanded),
        "魔杖" => ("魔杖", OneHanded),
        _ => return None,
    };
    (!kind.starts_with("单手") || slot == OneHanded).then_some((name, slot))
}

pub(super) fn weapon_slot(kind: &str) -> Option<WeaponSlot> {
    weapon_type(kind).map(|(_, slot)| slot)
}

pub(super) fn matches_slot(kind: &str, slot: &str) -> bool {
    if let Some(weapon) = weapon_slot(slot) {
        return weapon_slot(kind) == Some(weapon);
    }
    match slot {
        "戒指一" | "戒指二" => kind.ends_with("戒指"),
        _ => kind.ends_with(slot),
    }
}

pub(super) fn aspect_prefix(name: &str) -> Option<&str> {
    ["的威能", "之威能", "威能"].iter()
        .find_map(|suffix| name.trim().strip_suffix(suffix))
        .filter(|prefix| !prefix.is_empty())
}

pub(super) fn target_choices(kind: &str, title: &str, targets: &[GearAffixes]) -> Result<Vec<usize>, AffixIssue> {
    let known_armor = |text: &str| ["头盔", "胸甲", "手套", "裤子", "靴子", "护符", "戒指"]
        .iter().any(|slot| text.ends_with(slot));
    let use_title = weapon_slot(kind).is_none() && !known_armor(kind);
    if use_title && !known_armor(title) {
        return Err(AffixIssue::ReadFailed);
    }
    let candidates = targets.iter().enumerate().filter(|(_, target)| {
        if use_title {
            weapon_slot(&target.slot).is_none() && matches_slot(title, &target.slot)
        } else {
            matches_slot(kind, &target.slot)
        }
    });
    // Preserve source order. A matching aspect or unique name is evidence
    // for that item's text, never evidence of the current ring or hand.
    let indices: Vec<_> = candidates.map(|(i, _)| i).collect();
    if indices.is_empty() { return Err(AffixIssue::NoTarget); }
    Ok(indices)
}

pub(super) fn read_item_power(text: &str) -> Option<u32> {
    // Header location tolerates incomplete OCR. Numeric comparison requires
    // a single unambiguous value and the complete label on that same line.
    let digits = text.trim().strip_suffix("物品强度")?.trim_end();
    if !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|&value| value > 0)
}

// A normal item can repeat the bare equipment type in the larger name
// and the smaller type line. A lone slot word or a partial power label is
// insufficient. Never infer a rarity or a missing item name from the guide.
pub(super) fn plain_type(lines: &[Line], kind: &Line, power: &Line, height: usize) -> bool {
    let name = kind.text.trim();
    if !matches!(name, "头盔" | "胸甲" | "手套" | "裤子" | "靴子" | "戒指" | "护符")
        && weapon_name(name).is_none()
    {
        return false;
    }
    let unit = |v: i32| (v * height as i32 + 600) / 1200;
    let k = kind.rect;
    if read_item_power(&power.text).is_none() || (power.rect.x - k.x).abs() > unit(6)
        || power.rect.y - k.y < k.h / 2 || power.rect.y - k.y > k.h * 2
    {
        return false;
    }
    let mut above = lines.iter().filter(|l| {
        let r = l.rect;
        (k.x - r.x).abs() <= unit(8) && r.y < k.y && k.y - r.y <= unit(52)
            && l.text.chars().any(char::is_alphabetic)
    });
    let Some(title) = above.next() else { return false };
    let t = title.rect;
    above.next().is_none() && title.text.trim() == name && t.h > k.h && t.w > k.w
        && (k.y - t.y - t.h).abs() <= unit(12)
}

fn type_label(text: &str) -> &str {
    text.split(['(', '（', '[', '［', '【']).next().unwrap_or_default()
}

// A long weapon heading can wrap inside the parenthesized damage class.
// Keep the original type row for title lookup, stamping and highlighting.
// Only the qualifier may wrap, never the weapon name or its hand count.
fn wrapped_weapon_kind<'a>(lines: &'a [Line], power: &Line, height: usize) -> Option<&'a Line> {
    read_item_power(&power.text)?;
    let unit = |n: i32| (n * height as i32 + 576) / 1152;
    let mut above = lines.iter().rev().filter(|line| {
        line.rect.y < power.rect.y && (line.rect.x - power.rect.x).abs() <= unit(8)
    });
    let tail = above.next()?;
    let kind = above.next()?;
    if kind.number_x.is_some() || tail.number_x.is_some() { return None; }
    for (a, b) in [(kind.rect, tail.rect), (tail.rect, power.rect)] {
        let gap = b.y - a.y;
        if !(1..unit(37)).contains(&gap) || (gap - a.h).abs() > unit(10)
            || (a.h - b.h).abs() > unit(6)
        {
            return None;
        }
    }
    let first = kind.text.trim();
    let label = type_label(first);
    let name = letters(label);
    let weapon = RARITIES.into_iter().find_map(|grade| name.split_once(grade))?.1;
    weapon_name(weapon)?;
    let suffix = format!("{}{}", &first[label.len()..], tail.text.trim());
    let damage = suffix.strip_prefix(['(', '（']).and_then(|v| v.strip_suffix([')', '）']))
        .or_else(|| suffix.strip_prefix(['[', '［', '【'])?.strip_suffix([']', '］', '】']))?;
    matches!(damage.trim(), "劈砍" | "钝击").then_some(kind)
}

pub(super) fn match_tooltip(
    lines: &[Line],
    targets: &[GearAffixes],
    height: usize,
) -> Result<Option<AffixView>, (AffixIssue, RectI)> {
    let scale = height as f32 / 1152.0;
    let scaled = |n: f32| (n * scale).round() as i32;
    let mut powers = lines.iter().filter(|power| {
        let text = letters(&power.text);
        (text.contains("物品强度") || text.contains("物品度")) && power.number_x.is_some()
    });
    let Some(first_power) = powers.clone().next() else {
        return Ok(None);
    };
    let (power, kind) = powers
        .find_map(|power| {
            let kind = lines.iter().rev().find(|line| {
                let delta = power.rect.y - line.rect.y;
                let text = letters(&line.text);
                // OCR can drop the first word of a weapon's rarity, shifting its
                // measured left edge, while the weapon type itself is intact.
                let max_inset = if weapon_slot(&text).is_some() {
                    38.0
                } else {
                    18.0
                };
                delta > 0
                    && delta < scaled(37.0)
                    && (power.rect.x - line.rect.x).abs() < scaled(max_inset)
                    && (RARITIES.iter().any(|rarity| text.contains(rarity))
                        || plain_type(lines, line, power, height))
            }).or_else(|| wrapped_weapon_kind(lines, power, height))?;
            Some((power, kind))
        })
        .ok_or((AffixIssue::ReadFailed, first_power.rect))?;
    let header = RectI {
        x: power.rect.x,
        y: kind.rect.y,
        w: scaled(130.0),
        h: (power.rect.y + power.rect.h) - kind.rect.y,
    };
    let title = lines
        .iter()
        .rev()
        .find(|line| {
            let delta = kind.rect.y - line.rect.y;
            // Long names and greater-affix icons can take a second title line.
            delta > 0
                && delta < scaled(88.0)
                && (line.rect.x - power.rect.x).abs() < scaled(48.0)
                && line.text.chars().any(char::is_alphabetic)
        })
        .ok_or((AffixIssue::ReadFailed, header))?;
    let kind_text = letters(type_label(&kind.text));
    // Stars can wrap below a long name and be decoded as a single letter.
    // Keep a real one-letter tail only when it completes the printed slot.
    // For uniques, also allow a second line of text in the same title font.
    let mut title_name = title.text.replace(' ', "");
    let mut title_rect = title.rect;
    let square = title.rect.w <= title.rect.h * 5 / 4
        && title_name.chars().filter(|c| c.is_alphabetic()).count() == 1;
    // A single Han character can share a mythic continuation line with
    // the greater-affix star. Exclude a lone star decoded as a letter.
    let marked = title_name.strip_suffix('*').unwrap_or(&title_name);
    let starred = marked.strip_suffix('·').filter(|s| {
        kind_text.contains("神话暗金")
            && (title.rect.h * 3 / 2..=title.rect.h * 9 / 4).contains(&title.rect.w)
            && s.chars().count() == 1 && s.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
    });
    let unique_tail = kind_text.contains("暗金") && title.rect.h > kind.rect.h
        && (scaled(26.0)..=scaled(48.0)).contains(&(kind.rect.y - title.rect.y))
        && (starred.is_some()
            || (title_name.chars().all(char::is_alphabetic) && title_name.chars().count() >= 2));
    let mut weapon_tail = None;
    if square || unique_tail {
        let mut previous = lines.iter().rev().filter(|prev| {
            let gap = title.rect.y - prev.rect.y;
            (scaled(21.0)..=scaled(39.0)).contains(&gap)
                && kind.rect.y - prev.rect.y < scaled(88.0)
                && (prev.rect.x - power.rect.x).abs() <= scaled(12.0)
                && prev.rect.w >= 3 * prev.rect.h
                && prev.text.chars().filter(|c| c.is_alphabetic()).count() >= 3
        });
        if let (Some(prev), None) = (previous.next(), previous.next()) {
            let mut first = prev.text.replace(' ', "");
            let same_font = (title.rect.x - prev.rect.x).abs() <= scaled(6.0)
                && (title.rect.h - prev.rect.h).abs() <= scaled(6.0)
                && (title.rect.y - prev.rect.y - prev.rect.h).abs() <= scaled(8.0)
                && first.chars().all(char::is_alphabetic);
            let completes_slot = square && kind_text.strip_suffix(&title_name)
                .and_then(|s| s.chars().next_back()).is_some_and(|c| first.ends_with(c));
            let wrapped = unique_tail && first.chars().count() >= 5 && prev.rect.w >= 5 * prev.rect.h
                && prev.rect.w >= title.rect.w && prev.rect.h > kind.rect.h
                && !["已装备", "物品强度", "暗金", "传奇", "装备时损失"]
                    .iter().any(|term| first.contains(term) || title_name.contains(term));
            if same_font && (completes_slot || wrapped) {
                first.push_str(starred.unwrap_or(&title_name));
                title_name = first;
                title_rect = prev.rect;
            } else if square {
                // A one-character weapon name can occupy the entire
                // second line. Keep slot selection on the first line.
                if same_font && title.rect.h > kind.rect.h && prev.rect.w >= 5 * prev.rect.h
                    && kind_text.strip_prefix("传奇") == Some(title_name.as_str()) {
                    weapon_tail = Some(title_name);
                }
                title_name = first;
                title_rect = prev.rect;
            }
        }
    }
    let title_text = letters(&title_name);
    let choices = target_choices(&kind_text, &title_text, targets).map_err(|issue| (issue, header))?;
    let target_index = choices[0];
    let target = &targets[target_index];

    let left = power.rect.x;
    let weapon_type = weapon_type(&kind_text)
        .zip(weapon_type(&target.slot))
        .map(|((actual, _), (expected, _))| WeaponTypeCheck { actual, expected });
    let mut rows = Vec::new();
    // A wrapped physical title is common to all guide views. Corroborate
    // the last glyph against any compatible weapon, without picking a hand.
    if let Some(check) = &weapon_type {
        if weapon_tail.as_deref() == Some(check.actual) && choices.iter().any(|&i| {
            let candidate = &targets[i];
            weapon_name(&candidate.slot).is_some_and(|(name, _)| name == check.actual)
                && aspect_prefix(&candidate.name).is_some_and(|p| title_name.starts_with(p))
        }) {
            title_name.push_str(check.actual);
        }
        if check.matched() { rows.push(mark_row(left, kind.rect, height)); }
    }
    Ok(Some(AffixView {
        slot: weapon_type
            .as_ref()
            .map_or_else(|| target.slot.clone(), |check| check.expected.into()),
        title: title_name,
        rows,
        prism_rows: Vec::new(),
        stats: Vec::new(),
        rolls: Vec::new(),
        changes: Vec::new(),
        traits: traits::Observed::default(),
        effect_details: Vec::new(), talisman_slot: None,
        sockets: sockets::Hints::default(),
        weapon_type,
        power_line: read_item_power(&power.text).map(|value| (value, power.rect)),
        power_target: target.item_power,
        missing: Vec::new(),
        total: target.labels.len() + target.unresolved,
        unresolved: target.unresolved,
        target_index,
        choices,
        alt_switch: false,
        kind_rect: kind.rect,
        title_rect,
        legendary: kind_text.contains("传奇"),
        complete: false,
        has_affix_body: false,
        card: RectI {
            x: (left - scaled(710.0)).max(scaled(12.0)),
            y: title_rect.y,
            w: scaled(256.0),
            h: 0,
        },
        header,
    }))
}
