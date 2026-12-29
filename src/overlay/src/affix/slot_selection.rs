//! Bind the already-read tooltip to the actual source slot. OCR completion
//! order, item names and affix overlap must not decide which ring is shown.
use super::{rune_item::white_rail, weapon_slot, AffixScanner, AffixView, WeaponSlot};
use crate::{build_data::BuildVariant, paragon::Frame, scene::PanelInput};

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

    fn rails(self, frame: &Frame<'_>) -> [bool; 2] {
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
        slots.map(|(inset, cy, half)| {
            let (x, y) = (frame.width as i32 - px(inset), px(cy));
            let focused = |cx| {
                rail(cx, y, true, -half) && rail(cx, y, true, half) && rail(cx, y, false, 61.)
            };
            if focused(x) { return true; }
            // The paper doll can shift horizontally in a crafting panel. Search
            // a narrow band around the right anchor for the entire ring outline,
            // never widen a single edge test or borrow the adjacent slot's rim.
            let reach = px(half / 6.);
            self == Self::Rings && (x - reach..=x + reach).any(|cx| {
                rail(cx, y, false, -61.) && focused(cx)
            })
        })
    }

    #[cfg(test)]
    fn worn(self, frame: &Frame<'_>) -> Option<bool> {
        SlotChoice::resolve(self.rails(frame), true, PanelInput::KeyboardMouse, false).secondary
    }

    fn target(
        self,
        variant: &BuildVariant,
        views: &[AffixView],
        wanted: Option<bool>,
    ) -> Selection {
        let Some(wanted) = wanted else {
            return Selection::Uncertain;
        };
        let mut selected = Selection::Missing;
        for (index, view) in views.iter().enumerate() {
            // A legacy projection with no source is not a known empty hand.
            let Some(secondary) = self.secondary(variant, view) else {
                return Selection::Uncertain;
            };
            if secondary == wanted {
                if selected != Selection::Missing { return Selection::Uncertain; }
                selected = Selection::View(index);
            }
        }
        selected
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Selection {
    View(usize),
    Missing,
    Uncertain,
}

impl Default for Selection {
    fn default() -> Self {
        Self::View(0)
    }
}

// Report the evidence used by this tick, including an inconclusive result.
// A bag comparison can decorate both compatible items without focusing either.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct SlotChoice {
    rails: [bool; 2],
    lone_worn: bool,
    secondary: Option<bool>,
}

impl SlotChoice {
    fn resolve(rails: [bool; 2], lone_worn: bool, input: PanelInput, alt: bool) -> Self {
        let secondary = match (input, rails) {
            (PanelInput::Uncertain, _) | (_, [true, true]) => None,
            (_, [false, false]) if lone_worn => None,
            (PanelInput::Xbox, _) => Some(rails[1]),
            // Only an equipped item starts from its actual hand. A keyboard
            // bag or chat comparison always starts at ring one / main hand.
            _ => Some((lone_worn && rails[1]) ^ alt),
        };
        Self {
            rails,
            lone_worn,
            secondary,
        }
    }
}

impl AffixScanner {
    pub(crate) fn select_live_slot(
        &mut self,
        variant: &BuildVariant,
        class: &str,
        frame: &Frame<'_>,
        input: PanelInput,
        alternate: bool,
    ) -> (bool, Option<SlotChoice>) {
        let mut changed = false;
        let mut decision = None;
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
            let (owner, choice) = *decision.get_or_insert_with(|| {
                (
                    pair,
                    SlotChoice::resolve(pair.rails(frame), self.lone_worn, input, alternate),
                )
            });
            // An unrelated comparison cannot inherit the focused item's slot.
            let next = if owner == pair {
                pair.target(variant, &track.views, choice.secondary)
            } else {
                Selection::Uncertain
            };
            if let Selection::View(index) = next {
                let alt_switch = !input.masks_mouse() && matches!(
                    pair.target(variant, &track.views, choice.secondary.map(|v| !v)),
                    Selection::View(_)
                );
                let view = &mut track.views[index];
                changed |= view.alt_switch != alt_switch;
                view.alt_switch = alt_switch;
            }
            changed |= track.selected != next;
            track.selected = next;
        }
        (changed, decision.map(|(_, choice)| choice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_evidence_controls_alt_and_conflicting_or_missing_rails() {
        use PanelInput::*;
        for alt in [false, true] {
            for input in [KeyboardMouse, Xbox, Outside, Uncertain] {
                for worn in [false, true] {
                    for rails in [[true, false], [false, true], [true, true], [false, false]] {
                        let wanted = SlotChoice::resolve(rails, worn, input, alt).secondary;
                        if input == Uncertain || rails == [true; 2] || (worn && rails == [false; 2])
                        {
                            assert_eq!(wanted, None);
                        } else if input == Xbox {
                            assert_eq!(wanted, Some(rails[1]));
                        } else if worn {
                            assert_eq!(wanted, Some(rails[1] != alt));
                        } else {
                            assert_eq!(wanted, Some(alt));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn ring_choice_requires_one_target_on_each_side() {
        use super::super::tests::target;
        let mut variant: BuildVariant = serde_json::from_value(serde_json::json!({
            "name":"test", "totalPoints":0, "nodes":[]
        }))
        .unwrap();
        variant.gear_affixes = vec![target("戒指二", "", &[]), target("戒指一", "", &[])];
        let view = |target_index| AffixView {
            target_index,
            ..Default::default()
        };
        let choose = |views: &[AffixView], wanted| Pair::Rings.target(&variant, views, wanted);
        assert_eq!(choose(&[view(0), view(1)], Some(false)), Selection::View(1));
        assert_eq!(choose(&[view(1), view(0)], Some(false)), Selection::View(0));
        assert_eq!(choose(&[view(1)], Some(true)), Selection::Missing);
        assert_eq!(
            choose(&[view(1), view(1)], Some(false)),
            Selection::Uncertain
        );
        assert_eq!(choose(&[view(0), view(1)], None), Selection::Uncertain);
        assert_eq!(choose(&[view(0), view(2)], Some(true)), Selection::Uncertain);
        variant.gear_affixes = vec![target("剑", "", &[])];
        for hand in [false, true] {
            assert_eq!(Pair::Barbarian.target(&variant, &[view(0)], Some(hand)), Selection::Uncertain);
        }
    }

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
