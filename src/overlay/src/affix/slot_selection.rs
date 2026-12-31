//! Bind the already-read tooltip to the actual source slot. OCR completion
//! order, item names and affix overlap must not decide which ring is shown.
use super::{compare_icon::Evidence, rune_item::white_rail, weapon_slot, AffixScanner, AffixView, WeaponSlot};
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
        let class = match self {
            Self::Barbarian => "Barbarian",
            Self::Rogue => "Rogue",
            Self::Rings => return None,
        };
        variant.dual_wield_offhand(class, view.target_index)
    }

    fn slots(self) -> [(f32, f32, f32); 2] {
        match self {
            Self::Rings => [(82., 421., 42.), (82., 547., 42.)],
            Self::Barbarian => [(363., 805., 41.), (287., 805., 41.)],
            Self::Rogue => [(167.5, 802.5, 41.), (85., 802.5, 41.)],
        }
    }

    fn centers(self, frame: &Frame<'_>) -> [(i32, i32); 2] {
        let px = |v: f32| (v * frame.height as f32 / 1440.).round() as i32;
        self.slots().map(|(inset, cy, _)| (frame.width as i32 - px(inset), px(cy)))
    }

    fn rails(self, frame: &Frame<'_>) -> [bool; 2] {
        // Same white side rails and base as the socketable-tab paper doll.
        // Anchor to the right of the client, never to the desktop pointer.
        let scale = frame.height as f32 / 1440.;
        let px = |f: f32| (f * scale).round() as i32;
        let rail = white_rail(frame.pixels, (frame.width, frame.height));
        self.slots().map(|(inset, cy, half)| {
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
        SlotChoice::resolve(self.rails(frame), true, PanelInput::KeyboardMouse, None, None).secondary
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
    comparison: Option<Evidence>,
    secondary: Option<bool>,
}

impl SlotChoice {
    fn resolve(
        rails: [bool; 2],
        lone_worn: bool,
        input: PanelInput,
        alternate: Option<bool>,
        comparison: Option<Evidence>,
    ) -> Self {
        let focus = (rails[0] != rails[1]).then_some(rails[1]);
        let secondary = match (input, rails, comparison) {
            (PanelInput::Uncertain, _, _) | (_, [true, true], _) => None,
            // Direct inspection follows the item wearing the white frame.
            // A modifier cannot change the item currently under that frame.
            _ if lone_worn => focus,
            (_, _, Some(Evidence::Conflict)) => None,
            (_, _, Some(Evidence::Slot(slot))) => {
                focus.is_none_or(|active| active == slot).then_some(slot)
            }
            // Never switch against a pending or unreadable equipped card.
            (_, _, Some(Evidence::Unknown)) => focus,
            // With no in-game comparison the player can still browse the
            // two guide targets. A replay without recorded input cannot.
            (_, _, None) => focus.or(alternate),
        };
        Self {
            rails,
            lone_worn,
            comparison,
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
        alternate: impl Into<Option<bool>>,
    ) -> (bool, Option<SlotChoice>) {
        let alternate = alternate.into();
        let pair_of = |track: &super::CardTrack| {
            let view = track.views.first()?;
            Pair::for_item(class, &variant.gear_affixes.get(view.target_index)?.slot)
        };
        let owners = self.cards.each_ref().map(pair_of);
        let Some(pair) = owners[0].or(owners[1]) else { return (false, None) };
        let comparison = self.card_bounds()[1].map(|_| {
            if owners[1] == Some(pair) {
                self.comparison.inspect(frame, &self.cards[1], pair.centers(frame), alternate)
            } else {
                Evidence::Unknown
            }
        });
        let choice = SlotChoice::resolve(pair.rails(frame), self.lone_worn, input, alternate, comparison);
        let mut changed = false;
        for (track, owner) in self.cards.iter_mut().zip(owners) {
            let Some(owner) = owner else { continue };
            let next = if owner == pair {
                pair.target(variant, &track.views, choice.secondary)
            } else {
                Selection::Uncertain
            };
            if let Selection::View(index) = next {
                let switchable = !self.lone_worn && matches!(
                    pair.target(variant, &track.views, choice.secondary.map(|v| !v)),
                    Selection::View(_)
                );
                let view = &mut track.views[index];
                let key = switchable.then_some(if input == PanelInput::Xbox { "Y" } else { "Alt" });
                changed |= view.compare_key != key;
                view.compare_key = key;
            }
            changed |= track.selected != next;
            track.selected = next;
        }
        if changed {
            let result = match (pair, choice.secondary) {
                (_, None) => "unconfirmed",
                (Pair::Rings, Some(false)) => "upper_ring",
                (Pair::Rings, Some(true)) => "lower_ring",
                (_, Some(false)) => "main_hand",
                (_, Some(true)) => "off_hand",
            };
            crate::telemetry::event(crate::telemetry::Level::Info, "comparison_slot", result);
        }
        (changed, Some(choice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_evidence_controls_alt_and_conflicting_or_missing_rails() {
        use PanelInput::*;
        for input in [KeyboardMouse, Xbox, Outside, Uncertain] {
            for key in [None, Some(false), Some(true)] {
                let resolve = |rails, worn, compare| SlotChoice::resolve(
                    rails, worn, input, key, compare,
                ).secondary;
                let known = |value| if input == Uncertain { None } else { Some(value) };
                for side in [true, false] {
                    let marked = [!side, side];
                    let visible = Some(Evidence::Slot(side));
                    assert_eq!(resolve(marked, true, None), known(side));
                    assert_eq!(resolve([false; 2], false, visible), known(side));
                    assert_eq!(resolve([side, !side], false, visible), None);
                    assert_eq!(resolve([true; 2], false, visible), None);
                    assert_eq!(resolve(marked, false, Some(Evidence::Unknown)), known(side));
                    assert_eq!(resolve(marked, false, Some(Evidence::Conflict)), None);
                }
                assert_eq!(resolve([false; 2], true, None), None);
                assert_eq!(resolve([false; 2], false, Some(Evidence::Unknown)), None);
                assert_eq!(resolve([false; 2], false, None), key.and_then(known));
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
