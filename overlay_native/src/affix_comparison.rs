//! F8 compares two visible rolls. Planner values, tier ranges, base stats
//! and the game's loss footer are not measurements of either item.
use super::AffixView;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Roll {
    stat: usize,
    hundredths: i64,
    percent: bool,
    ranged: bool,
    reported_change: Option<i64>,
}

// Accept a decimal with at most two fractional digits and well-formed
// thousands separators. Keep integer hundredths for signed subtraction.
fn amount(text: &str) -> Option<i64> {
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) if (1..=2).contains(&fraction.len()) => (whole, fraction),
        Some(_) => return None,
        None => (text, ""),
    };
    let mut groups = whole.split(',');
    let head = groups.next()?;
    if head.is_empty()
        || (whole.contains(',') && head.len() > 3)
        || groups.any(|g| g.len() != 3)
        || !whole.bytes().all(|c| c.is_ascii_digit() || c == b',')
        || !fraction.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let value: u32 = whole.replace(',', "").parse().ok()?;
    let cents = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<i64>().ok()? * 10,
        _ => fraction.parse::<i64>().ok()?,
    };
    Some(i64::from(value) * 100 + cents)
}

impl Roll {
    fn read(raw: &str, stat: usize) -> Option<Self> {
        let text: String = raw
            .strip_prefix('+')?
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| match c {
                '［' | '【' => '[',
                '］' | '】' => ']',
                '（' | '{' => '(',
                '）' | '}' => ')',
                '％' => '%',
                '−' | '–' => '-',
                '，' => ',',
                other => other,
            })
            .collect();
        let split = text.find(|c: char| !c.is_ascii_digit() && !matches!(c, ',' | '.'))?;
        let hundredths = amount(&text[..split])?;
        let rest = &text[split..];
        let percent = rest.starts_with('%');
        let rest = rest.strip_prefix('%').unwrap_or(rest);
        let split = rest.find(['[', '(']).unwrap_or(rest.len());
        let mut tail = &rest[split..];
        let ranged = tail.starts_with('[');
        // A single decorative glyph between the name and its range can be
        // recognized as a plus. Do not consume another number or a unit.
        let mut name = &rest[..split];
        if ranged {
            name = name
                .strip_suffix(['★', '✦', '◆', '◇', '▲', '▶', '。', '+'])
                .unwrap_or(name);
        }
        if name.is_empty() || !name.chars().all(char::is_alphabetic) {
            return None;
        }
        if ranged {
            let (range, rest) = tail[1..].split_once(']')?;
            let (lo, hi) = range.split_once('-')?;
            let endpoint = |s: &str| {
                amount(if percent {
                    s.strip_suffix('%').unwrap_or(s)
                } else {
                    s
                })
            };
            if !(endpoint(lo)?..=endpoint(hi)?).contains(&hundredths) {
                return None;
            }
            tail = if percent {
                rest.strip_prefix('%').unwrap_or(rest)
            } else {
                rest
            };
        }
        let reported_change = if tail.is_empty() {
            None
        } else {
            let delta = tail.strip_prefix('(')?.strip_suffix(')')?;
            let sign = if delta.starts_with('-') { -1 } else { 1 };
            let n = delta.strip_prefix(['+', '-'])?;
            Some(
                sign * amount(if percent {
                    n.strip_suffix('%').unwrap_or(n)
                } else {
                    n
                })?,
            )
        };
        Some(Self {
            stat,
            hundredths,
            percent,
            ranged,
            reported_change,
        })
    }

    fn difference(&self, equipped: &Self) -> Option<String> {
        let diff = self.hundredths - equipped.hundredths;
        // A game-supplied delta must agree. Without it, both actual values
        // have to lie within independently read ranges on their own cards.
        if self.percent != equipped.percent
            || equipped.reported_change.is_some()
            || self
                .reported_change
                .map_or(!self.ranged || !equipped.ranged, |n| n != diff)
        {
            return None;
        }
        if diff == 0 {
            return Some("持平".into());
        }
        let direction = if diff > 0 { "增加" } else { "减少" };
        let value = diff.abs();
        let decimal = format!("{}.{:02}", value / 100, value % 100);
        let number = decimal.trim_end_matches('0').trim_end_matches('.');
        let unit = if self.percent { " 个百分点" } else { "" };
        Some(format!("{direction} {number}{unit}"))
    }
}

impl AffixView {
    pub(super) fn observe_roll(&mut self, raw: &str, name: &str, marked: bool) {
        // Count even a second unmarked occurrence. One normal and one
        // tempered roll must not be paired by order or silently summed.
        if let Some(index) = self.stats.iter().position(|(_, key, _)| key == name) {
            self.rolls.retain(|r| r.stat != index);
        } else if marked {
            if let Some(roll) = Roll::read(raw, self.stats.len()) {
                self.rolls.push(roll);
            }
        }
    }

    pub(crate) fn append_comparison(&self, equipped: &Self, lines: &mut Vec<String>) {
        let common = self
            .stats
            .iter()
            .filter(|(_, name, _)| equipped.stats.iter().any(|(_, other, _)| other == name))
            .count();
        if common == 0 {
            return;
        }
        let start = lines.len();
        if self.target_index == equipped.target_index
            && self.slot == equipped.slot
            && self.complete
            && equipped.complete
        {
            for roll in &self.rolls {
                let name = &self.stats[roll.stat].1;
                let Some(other) = equipped.rolls.iter().find(|r| equipped.stats[r.stat].1 == *name) else {
                    continue;
                };
                if let Some(change) = roll.difference(other) {
                    if lines.len() == start {
                        lines.push("同名词条 · 焦点相比已装".into());
                    }
                    lines.push(format!("{change}  {name}"));
                }
            }
        }
        if lines.len() == start {
            lines.push("同名词条差值待确认".into());
        } else if lines.len() - start - 1 < common {
            lines.push("其余同名词条差值待确认".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::affix::{
        match_tooltip,
        tests::{match_rows, target},
        Line, RectI,
    };

    fn chest(body: &[&str]) -> AffixView {
        let targets = [target(
            "胸甲",
            "冷月",
            &["怒气回复", "护甲值", "生命上限", "暴击几率"],
        )];
        let lines: Vec<_> = ["冷月的回声", "先祖传奇胸甲", "820 物品强度"]
            .into_iter()
            .chain(body.iter().copied())
            .enumerate()
            .map(|(i, text)| Line {
                text: text.into(),
                rect: RectI {
                    x: 48,
                    y: 15 + i as i32 * 28,
                    w: 210,
                    h: 19,
                },
                number_x: (i > 1 && text.chars().any(|c| c.is_ascii_digit())).then_some(48),
            })
            .collect();
        let view = match_tooltip(&lines, &targets, 1152).unwrap().unwrap();
        match_rows(view, &targets[0], &lines, 1152)
    }

    fn compare(focus: &AffixView, equipped: &AffixView) -> Vec<String> {
        let mut out = Vec::new();
        focus.append_comparison(equipped, &mut out);
        out
    }

    #[test]
    fn current_values_and_units_are_checked_against_each_card() {
        let focus = chest(&[
            "+4 怒气回复 [2 - 4] (+1)",
            "+924 护甲值 [830-960] (-101)",
            "+6.25% 暴击几率 [6 - 7]%",
            "装备时损失属性",
            "+275 生命上限 [240 - 310]",
        ]);
        let equipped = chest(&[
            "+3 怒气回复 [2 - 3]",
            "+1,025 护甲值 [950 - 1,110]",
            "+5.5% 暴击几率 [4%-6%]",
            "+275 生命上限 [240 - 310]",
            "需要等级 58",
        ]);
        assert_eq!(
            compare(&focus, &equipped),
            [
                "同名词条 · 焦点相比已装",
                "增加 1  怒气回复",
                "减少 101  护甲值",
                "增加 0.75 个百分点  暴击几率"
            ]
        );
        assert_eq!(
            compare(&equipped, &focus),
            [
                "同名词条 · 焦点相比已装",
                "减少 0.75 个百分点  暴击几率",
                "其余同名词条差值待确认"
            ]
        );
        let same = chest(&["+3 怒气回复 [2 - 3]", "需要等级 55"]);
        assert_eq!(compare(&same, &equipped)[1], "持平  怒气回复");
    }

    #[test]
    fn one_range_icon_cannot_introduce_a_second_number() {
        let equipped = chest(&["+2 怒气回复。 [1 - 3]", "需要等级 58"]);
        for icon in ['+', '★', '▲', '◆', '▶'] {
            let line = format!("+3 怒气回复{icon}[2-4](+1)");
            let focus = chest(&[&line, "需要等级 58"]);
            assert_eq!(compare(&focus, &equipped)[1], "增加 1  怒气回复");
        }
        for invalid in [
            "+3 怒气回复+2[2-4](+1)",
            "+3 怒气回复%[2-4](+1)",
            "+3 怒气回复++[2-4]",
        ] {
            assert!(Roll::read(invalid, 0).is_none());
        }
    }

    #[test]
    fn unknown_is_not_a_zero_and_duplicate_rolls_are_not_summed() {
        let equipped = chest(&["+175 护甲值 [120 - 220]", "需要等级 58"]);
        for body in [
            vec![
                "+190 护甲值 [170 - 205]",
                "+200 护甲值 [170 - 205]",
                "需要等级 58",
            ],
            vec!["+190 护甲值 [170 - 205]"],
            vec!["+190 护甲值 [170 - 205] (-15)", "需要等级 58"],
            vec!["+390 护甲值 [170 - 205] (+215)", "需要等级 58"],
            vec!["+190% 护甲值 [170 - 205]%", "需要等级 58"],
            vec!["+190 护甲值", "需要等级 58"],
            vec!["×19% 护甲值 [15-20]%", "需要等级 58"],
        ] {
            assert_eq!(
                compare(&chest(&body), &equipped),
                ["同名词条差值待确认"],
                "{body:?}"
            );
        }
        let losses = chest(&["装备时损失属性", "+175 护甲值 [170 - 205]"]);
        assert!(compare(&losses, &equipped).is_empty());
        let mut other = equipped.clone();
        other.target_index = 1;
        assert_eq!(compare(&other, &equipped), ["同名词条差值待确认"]);
        for bad in [
            "1,22",
            "1,,000",
            "0.12.1",
            "1234,567",
            "1a",
            "-",
            "1.000",
            "99999999999",
        ] {
            assert_eq!(amount(bad), None, "{bad}");
        }
    }

    #[test]
    #[ignore = "needs packaged onnxruntime.dll beside the test executable"]
    fn smith_comparison_from_two_live_ocr_crops() {
        use crate::affix::AffixScanner;
        use std::path::Path;
        use std::time::{Duration, Instant};
        let truth: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../tests/equipment-baseline.json")).unwrap();
        let smith = truth.iter().find(|sample| sample["id"] == "smith").unwrap();
        let targets = [serde_json::from_value(smith["target"].clone()).unwrap()];
        let mut image = image::open("tests/fixtures/blacksmith-compare.jpg")
            .unwrap()
            .into_rgba8();
        for pixel in image.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let mut scanner = AffixScanner::new(Path::new("../data"), false);
        let start = Instant::now();
        loop {
            scanner.update(image.as_raw(), (1024, 576), &targets, true, 925, true, None);
            if let [Some(focus), Some(equipped)] = scanner.views() {
                assert_eq!(
                    compare(focus, equipped),
                    ["同名词条 · 焦点相比已装", "增加 1  怒气回复", "减少 382  护甲值"]
                );
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}
