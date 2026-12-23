//! Bind the already-read tooltip to the actual source slot. OCR completion
//! order, item names and affix overlap must not decide which ring is shown.
use super::{rune_item::white_rail, weapon_slot, AffixScanner, AffixView, WeaponSlot};
use crate::{build_data::BuildVariant, paragon::Frame};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pair {
    Rings,
    Barbarian,
    Rogue,
}

impl Pair {
    fn for_item(class: &str, label: &str) -> Option<Self> {
        if matches!(label, "戒指一" | "戒指二") {
            return Some(Self::Rings);
        }
        if weapon_slot(label) != Some(WeaponSlot::OneHanded) {
            return None;
        }
        match class {
            "Barbarian" => Some(Self::Barbarian),
            "Rogue" => Some(Self::Rogue),
            _ => None,
        }
    }

    fn secondary(self, variant: &BuildVariant, view: &AffixView) -> Option<bool> {
        if self == Self::Rings {
            return match variant.gear_affixes.get(view.target_index)?.slot.as_str() {
                "戒指一" => Some(false),
                "戒指二" => Some(true),
                _ => None,
            };
        }
        match (self, variant.gear_source(view.target_index)?.0) {
            (Self::Barbarian, "6") | (Self::Rogue, "12") => Some(false),
            (Self::Barbarian | Self::Rogue, "13") => Some(true),
            _ => None,
        }
    }

    fn worn(self, frame: &Frame<'_>) -> Option<bool> {
        // Same white side rails and base as the socketable-tab paper doll.
        // Anchor to the right of the client, never to the desktop pointer.
        let scale = frame.height as f32 / 1440.;
        let px = |f: f32| (f * scale).round() as i32;
        let rail = white_rail(frame.pixels, (frame.width, frame.height));
        let slots = match self {
            Self::Rings => [(82., 421., 42.), (82., 547., 42.)],
            Self::Barbarian => [(363., 805., 41.), (287., 805., 41.)],
            Self::Rogue => [(167.5, 802.5, 41.), (85., 802.5, 41.)],
        };
        let hits = slots.map(|(inset, cy, half)| {
            let (x, y) = (frame.width as i32 - px(inset), px(cy));
            rail(x, y, true, -half) && rail(x, y, true, half) && rail(x, y, false, 61.)
        });
        match hits {
            [true, false] => Some(false),
            [false, true] => Some(true),
            _ => None,
        }
    }
}

impl AffixScanner {
    pub(crate) fn select_live_slot(
        &mut self,
        variant: &BuildVariant,
        class: &str,
        frame: &Frame<'_>,
        alternate: bool,
    ) -> bool {
        let mut changed = false;
        let mut desired = None;
        for track in &mut self.cards {
            let Some(view) = track.views.first() else {
                continue;
            };
            let Some(target) = variant.gear_affixes.get(view.target_index) else {
                continue;
            };
            let Some(pair) = Pair::for_item(class, &target.slot) else {
                continue;
            };
            let secondary = *desired.get_or_insert_with(|| {
                let selected = pair.worn(frame);
                if self.lone_worn {
                    selected.map(|s| s ^ alternate)
                } else {
                    Some(alternate || selected.unwrap_or(false))
                }
            });
            // A missing target is not permission to use the other slot.
            let next = secondary
                .and_then(|wanted| {
                    let mut matches = track
                        .views
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| pair.secondary(variant, v) == Some(wanted));
                    let (i, _) = matches.next()?;
                    matches.next().is_none().then_some(i)
                })
                .unwrap_or(usize::MAX);
            changed |= track.selected != next;
            track.selected = next;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dual_weapons_only_in_the_two_supported_layouts() {
        for c in [
            "Barbarian",
            "Rogue",
            "Druid",
            "Necromancer",
            "Paladin",
            "Sorcerer",
            "Spiritborn",
            "Warlock",
        ] {
            for s in ["戒指一", "戒指二"] {
                assert_eq!(Pair::for_item(c, s), Some(Pair::Rings));
            }
            for label in [
                "双手剑",
                "双手钉锤",
                "盾牌",
                "聚能器",
                "图腾",
                "长杖",
                "弩",
                "弓",
            ] {
                assert_eq!(Pair::for_item(c, label), None);
            }
            assert_eq!(
                Pair::for_item(c, "剑").is_some(),
                matches!(c, "Barbarian" | "Rogue")
            );
        }
    }
    #[test]
    fn distinguish_both_borders_and_reject_two_or_no_selections() {
        for (w, h) in [(1920usize, 1080usize), (3440, 1440), (2560, 1351)] {
            let mut pixels = vec![0; w * h * 4];
            let read = |pixels: &[u8]| {
                Pair::Rings.worn(&Frame {
                    pixels,
                    width: w,
                    height: h,
                })
            };
            assert_eq!(read(&pixels), None);
            for cy in [547, 421] {
                let px = |x: i32| (x as f32 * h as f32 / 1440.).round() as i32;
                for k in -3..=3 {
                    for (dx, dy) in [(-42, 12 * k), (42, 12 * k), (8 * k, 61)] {
                        let i = ((px(cy) + px(dy)) as usize * w
                            + (w as i32 - px(82) + px(dx)) as usize)
                            * 4;
                        pixels[i..i + 3].fill(255);
                    }
                }
                assert_eq!(read(&pixels), if cy == 547 { Some(true) } else { None });
            }
        }
    }
}
