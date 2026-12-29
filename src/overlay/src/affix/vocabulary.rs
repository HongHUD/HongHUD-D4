//! Normalize OCR text and resolve ambiguous readings only against known labels.
use super::sockets;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) fn roll_text(text: &str) -> &str {
    let mut raw = text
        .trim_start_matches(|c: char| !c.is_alphanumeric() && c != '×' && c != '+');
    if !raw.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | 'x' | 'X' | '×')) {
        // The affix icon can be recognized as a letter or a Chinese
        // character directly before the value (for example "I。+6,565").
        if let Some(sign) = raw.char_indices().take(3).find_map(|(index, ch)| {
            let icon = || raw[..index].chars().filter(|c| c.is_alphanumeric()).count() == 1;
            ((ch == '+' || (matches!(ch, 'x' | 'X' | '×') && icon()))
                && raw[index + ch.len_utf8()..].starts_with(|c: char| c.is_ascii_digit()))
                .then_some(index)
        }) {
            raw = &raw[sign..];
        }
    }
    raw
}

pub(super) fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphabetic()).collect()
}

pub(super) fn affix_name(text: &str) -> String {
    let text = text.trim_end();
    letters(text.strip_suffix("（回火）").or_else(|| text.strip_suffix("(回火)")).unwrap_or(text))
}

#[derive(Default, Clone)]
pub(super) struct AffixVocabulary {
    pub(super) names: HashMap<String, Vec<char>>,
    pub(super) sockets: Arc<[Option<sockets::Target>]>,
}

impl AffixVocabulary {
    pub(super) fn new(labels: impl Iterator<Item = impl AsRef<str>>) -> Self {
        let names = labels.map(|label| affix_name(label.as_ref())).filter(|label| !label.is_empty())
            .map(|label| {
                let chars = label.chars().collect();
                (label, chars)
            }).collect();
        Self { names, sockets: Arc::default() }
    }

    pub(super) fn resolve(&self, text: &str) -> Option<&str> {
        let observed = label(text);
        if let Some((label, _)) = self.names.get_key_value(&observed) {
            return Some(label);
        }
        let multiplier = text.strip_prefix(['x', 'X', '×'])
            .and_then(|rest| rest.split_once(['%', '％']))
            .is_some_and(|(number, _)| {
                let number = number.trim();
                let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
                digits(number) || number.split_once('.').is_some_and(|(a, b)| digits(a) && digits(b))
            });
        let chars: Vec<_> = observed.chars().collect();
        let mut candidates = self.names.iter().filter(|(_, known)| near_affix(&chars, known, multiplier));
        let (label, _) = candidates.next()?;
        candidates.next().is_none().then_some(label.as_str())
    }
}

fn near_affix(observed: &[char], known: &[char], multiplier: bool) -> bool {
    if observed.len() == known.len() {
        if known.len() < 3 {
            return false;
        }
        let limit = if known.len() >= 6 { 2 } else { 1 };
        let multiplier = multiplier && known.ends_with(&['伤', '害', '增', '倍']);
        let mut errors = 0;
        for (&read, &expected) in observed.iter().zip(known) {
            if read != expected {
                errors += 1;
                if errors > limit || !(similar_glyph(read, expected)
                    || (multiplier && multiplier_glyph(read, expected))) {
                    return false;
                }
            }
        }
        return errors != 0;
    }
    if known.len() < 4 || observed.len().abs_diff(known.len()) != 1 {
        return false;
    }
    let (short, long) = if observed.len() < known.len() { (observed, known) } else { (known, observed) };
    let first = short.iter().zip(long).position(|(a, b)| a != b).unwrap_or(short.len());
    // An omission must be internal. An extra glyph must repeat a nearby one.
    short[first..] == long[first + 1..] && if observed.len() < known.len() {
        first > 0 && first < short.len()
    } else {
        long[first.saturating_sub(2)..first].contains(&long[first])
    }
}

// Confusions observed on independently rendered, JPEG-compressed multiplier
// lines. Never apply them to additive damage, short labels or effect prose.
fn multiplier_glyph(read: char, expected: char) -> bool {
    matches!((read, expected),
        ('言' | '吉' | '查' | '套' | '客' | '苦' | '答' | '署' | '喜', '害')
        | ('信' | '借' | '侣', '倍') | ('端' | '堪' | '陶', '增')
        | ('票' | '最' | '攀' | '婴' | '举' | '幂' | '要' | '晕', '暴')
        | ('晗', '暗') | ('需' | '箱' | '霸', '霜') | ('馅', '焰')
        | ('星', '圣') | ('系', '素')
    )
}

fn similar_glyph(read: char, expected: char) -> bool {
    matches!(
        (read, expected),
        ('直', '值') | ('问', '间') | ('童', '量') | ('カ', '力') | ('卒', '率') | ('夏', '复')
            | ('土', '上') | ('咸', '减') | ('甲', '申') | ('申', '甲')
            | ('囗', '口') | ('囙', '回') | ('曰', '日') | ('巳', '已')
    )
}

pub(super) fn label(text: &str) -> String {
    let text = text
        .split(['[', '［', '【', '(', '（'])
        .next()
        .unwrap_or("");
    letters(text.trim_start_matches(|c: char| {
        c.is_ascii_digit() || !c.is_alphabetic() || matches!(c, 'x' | 'X' | '乙' | '厶')
    }))
}
