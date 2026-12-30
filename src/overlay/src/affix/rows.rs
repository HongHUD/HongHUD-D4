//! Attribute, aspect and socket boundaries within an identified tooltip.
use super::{
    affix_name, aspect_prefix, gems, letters, prisms, roll_text, traits, weapon_slot, AffixView,
    AffixVocabulary, GearAffixes, Line, RectI, ScanJob, WeaponSlot, WeaponTypeCheck,
};
use crate::build_data::gear_effects::EffectKind;

pub(super) fn mark_row(left: i32, text: RectI, height: usize) -> RectI {
    let scaled = |n: f32| (n * height as f32 / 1152.0).round() as i32;
    RectI {
        x: left - scaled(1.0),
        y: text.y - scaled(2.0),
        w: scaled(366.0),
        h: text.h + scaled(4.0),
    }
}

pub(super) fn tooltip_end(lines: &[Line], header: RectI, height: usize) -> Option<i32> {
    let right = header.x + (height as f32 * 0.34) as i32;
    lines.iter().find_map(|line| {
        let text = letters(&line.text);
        (line.rect.y > header.y + header.h
            && line.rect.x >= header.x - 8
            && line.rect.x <= right
            && (["装备时损失属性", "需要等级", "出售价格", "耐久度", "空插槽", "账号绑定", "帐号绑定"]
                .iter()
                .any(|marker| text.contains(marker))
                || ["回火", "镶孔", "空镶孔", "插槽", "镶嵌", "已镶嵌"]
                    .iter()
                    .any(|marker| text.starts_with(marker))))
        .then_some(line.rect.y)
    })
}

// A rune word starts with a named offering ratio. Its activation text can
// touch the aspect's final line. Keep it in the card's text stamp, but never
// consume those rows as an aspect or a regular stat.
pub(super) fn rune_heading(text: &str) -> bool {
    let Some((name, rest)) = text.split_once(['(', '（']) else { return false };
    let Some((ratio, suffix)) = rest.split_once([')', '）']) else { return false };
    let Some((cost, gain)) = ratio.split_once(['/', '／']) else { return false };
    let number = |s: &str| s.trim().parse::<u32>().is_ok_and(|v| v > 0);
    if !number(cost) || !number(gain) { return false; }
    let count = name.chars().filter(|c| c.is_alphabetic()).take(3).count();
    // Two single-character runes need a named suffix as well. This only
    // bounds the socket region. The catalog must still prove the pair.
    count == 3 || (count == 2 && suffix.trim_start().strip_prefix(['-', '－', '–', '—'])
        .is_some_and(|words| words.chars().filter(|c| c.is_alphabetic()).take(2).count() == 2))
}

fn has_aspect_star(line: RectI, left: i32, job: &ScanJob) -> bool {
    let scale = |n: f32| (n * job.height as f32 / 1152.0).round() as i32;
    let crop = job.crop;
    let center = line.y + line.h / 2;
    // The orange star sits in the gutter to the left of the indented text.
    // The recognizer can omit it or return it as a separate text box.
    let xs = (left + scale(2.0)).max(crop.x)..(left + scale(18.0)).min(crop.x + crop.w);
    let ys = (center - scale(6.0)).max(crop.y)..(center + scale(6.0) + 1).min(crop.y + crop.h);
    let mut orange = 0;
    for y in ys {
        for x in xs.clone() {
            let i = ((y - crop.y) * crop.w + x - crop.x) as usize * 4;
            let [b, g, r, _] = job.pixels[i..][..4].try_into().unwrap();
            if r >= 125 && u8::saturating_sub(r, g) >= 35 && u8::saturating_sub(g, b) >= 25 {
                orange += 1;
                if orange >= scale(5.0).max(2) {
                    return true;
                }
            }
        }
    }
    false
}

pub(super) fn match_core_rows(
    mut view: AffixView,
    target: &GearAffixes,
    vocabulary: &AffixVocabulary,
    lines: &[Line],
    job: &ScanJob,
) -> AffixView {
    let aspect_matches = aspect_prefix(&target.name)
        .is_some_and(|prefix| letters(&view.title).starts_with(prefix));
    if aspect_matches {
        view.rows.push(view.title_rect);
    }
    let height = job.height;
    view.traits = traits::read_header(view.header, lines, height);
    let end = tooltip_end(lines, view.header, height);
    let scaled = |n: f32| (n * height as f32 / 1152.0).round() as i32;
    let left = view.header.x;
    let start = view.header.y + view.header.h;
    let sockets = lines.iter().find(|line| {
        line.rect.y >= start && line.rect.y < end.unwrap_or(i32::MAX)
            && (line.rect.x - left).abs() <= scaled(58.0) && rune_heading(&line.text)
    });
    let seen = gems::inspect(job, lines, view.header, end);
    let heading = sockets.map(|line| line.rect.y);
    view.read_sockets(job, lines, &seen, heading, end);
    let content_end = heading.into_iter().chain(seen.start).min().or(end);
    let mut stop = content_end.unwrap_or(start + scaled(360.0));
    if let Some(footer) = content_end.filter(|_| aspect_matches || view.legendary) {
        let details = lines.iter().filter(|line| {
            let inset = line.rect.x - left;
            line.rect.y >= start && line.rect.y < footer
                && (-scaled(8.0)..=scaled(58.0)).contains(&inset)
                && (inset >= scaled(12.0) || line.rect.w >= scaled(24.0))
                && line.text.chars().any(char::is_alphanumeric)
        });
        // Some cards have an additional starred seasonal affix above the
        // legendary effect. The last star introduces the effect at the bottom.
        let first = details.clone().rfind(|line| letters(&line.text).starts_with("已刻印"))
            .or_else(|| details.clone().rfind(|line| has_aspect_star(line.rect, left, job)));
        if let Some(first) = first {
            stop = first.rect.y;
            if aspect_matches && target.effects.is_none() {
                let mut bottom = stop - scaled(2.0);
                for line in details.filter(|line| line.rect.y >= stop) {
                    let mut row = mark_row(left, line.rect, height);
                    let next_bottom = (row.y + row.h).min(footer);
                    row.y = row.y.max(bottom);
                    row.h = next_bottom - row.y;
                    row.w = row.w.min(job.crop.x + job.crop.w - row.x);
                    if row.h > 4 && row.w > 0 {
                        view.rows.push(row);
                        bottom = next_bottom;
                    }
                }
            }
        }
    }
    let mut effect_rows = Vec::new();
    if let Some(plan) = &target.effects {
        let effects = plan.effects();
        let mut body = Vec::new();
        let limit = content_end.unwrap_or(start);
        // Only text from this complete card may supply observed values. A
        // separate bullet can be recognized as a character in the gutter.
        if end.is_some() && view.weapon_type.as_ref().is_none_or(WeaponTypeCheck::matched) {
            for line in lines {
                let inset = line.rect.x - left;
                if (start..limit).contains(&line.rect.y)
                    && (-scaled(8.0)..=scaled(58.0)).contains(&inset)
                    && !(inset < scaled(18.0) && line.rect.w <= scaled(14.0)
                        && line.rect.h <= scaled(14.0))
                {
                    body.push(line);
                }
            }
        }
        let observed: Vec<_> = body.iter().map(|line| line.text.as_str()).collect();
        let title_ok = if effects.requires_mythic_weapon() {
            !view.legendary && letters(&view.title) == letters(&target.name)
                && view.weapon_type.as_ref().is_some_and(WeaponTypeCheck::matched)
                && lines.iter().find(|l| l.rect == view.kind_rect)
                    .is_some_and(|l| l.text.contains("神话暗金"))
        } else {
            aspect_matches || letters(&view.title) == letters(&target.name)
        };
        let two_handed = view.legendary && view.weapon_type.as_ref().is_some_and(|check| {
            check.matched() && matches!(weapon_slot(check.actual),
                Some(WeaponSlot::TwoHandedBlade | WeaponSlot::TwoHandedBlunt | WeaponSlot::TwoHandedStaff))
        });
        let (hits, details) = effects.inspect(&observed, title_ok, two_handed);
        view.effect_details = details;
        let mut bottom = start;
        for (index, kind) in hits {
            let line = body[index];
            if matches!(kind, EffectKind::Primary | EffectKind::Transfigured) {
                stop = stop.min(line.rect.y);
            }
            effect_rows.push(line.rect.y);
            let mut row = mark_row(left, line.rect, height);
            let next_bottom = (row.y + row.h).min(limit);
            row.y = row.y.max(bottom);
            row.h = next_bottom - row.y;
            row.w = row.w.min(job.crop.x + job.crop.w - row.x);
            if row.h > 4 && row.w > 0 {
                view.rows.push(row);
                bottom = next_bottom;
            }
        }
    }
    // A standalone implicit belongs to the current complete item body.
    // Never consume a sentence, footer or a duplicate as an affix roll.
    if end.is_some() && view.weapon_type.is_some() {
        let mut rows = lines.iter().filter(|line| {
            (start..stop).contains(&line.rect.y)
                && (-scaled(8.0)..=scaled(54.0)).contains(&(line.rect.x-left))
                && line.text.trim() == "不可摧毁"
        });
        let first = rows.next();
        if rows.next().is_none() { view.traits.indestructible = first.map(|line| line.rect); }
    }
    let target_labels: Vec<_> = target.labels.iter().map(|name| affix_name(name)).collect();
    let core_labels: Vec<_> = job.core.iter().map(|name| affix_name(name)).collect();
    let mut found = vec![false; target_labels.len()];
    let mut candidates = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if line.rect.y < start || line.rect.y >= stop || (line.rect.x - left).abs() > scaled(58.0)
            || effect_rows.contains(&line.rect.y) {
            continue;
        }
        let raw = roll_text(&line.text);
        let numeric = raw.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | 'x' | 'X' | '×'));
        let explicit = raw.starts_with(['+', 'x', 'X', '×'])
            || raw
                .chars()
                .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ' ' | '%'))
                .any(|c| c == '%');
        if numeric && !explicit
            && line
                .number_x
                .is_none_or(|x| x < left + scaled(15.0) || x > left + scaled(53.0))
        {
            continue;
        }
        // A comparison delta can wrap independently of the affix name.
        if let Some(pool) = prisms::for_roll(raw) {
            view.prism_rows.push((mark_row(left, line.rect, height), pool));
        }
        if !numeric {
            continue;
        }
        let Some(name) = vocabulary.resolve(raw) else {
            continue;
        };
        // A header and footer alone do not prove we read the affix area.
        // Count known numeric non-target affixes too, after excluding base stats and losses.
        view.has_affix_body |= line.number_x.is_some();
        candidates.push((i, line, name));
    }
    let assignments = view.traits.assignments(job, left, &target.labels, &target_labels, &candidates, &mut found);
    for ((i, line, name), index) in candidates.into_iter().zip(assignments) {
        let marked = index.is_some() && line.number_x.is_some();
        let next = lines.get(i + 1).filter(|l| l.rect.y + l.rect.h <= stop);
        view.observe_roll(roll_text(&line.text), name, marked, job, line, next);
        // Core is a style on a matched slot target, never an independent match.
        if let Some(index) = index {
            let is_core = core_labels.iter().any(|core| core == name);
            view.traits.stat_targets.push(index);
            view.stats.push((view.rows.len(), name.to_owned(), is_core));
            view.rows.push(mark_row(left, line.rect, height));
        }
    }
    view.missing = target
        .labels
        .iter()
        .zip(found)
        .filter_map(|(name, present)| (!present).then(|| name.clone()))
        .collect();
    view.complete = end.is_some();
    if view.complete && job.card == 0 {
        view.collect_changes(job, lines, &target_labels, stop);
    }
    view
}
