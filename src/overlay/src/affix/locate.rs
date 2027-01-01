//! Bind locator detections to live tracks and preserve which side is equipped.
use super::{nearby, rune_item, single_card_direction, AffixScanner, RectI, LOCATE_WHILE_TRACKING};
use std::time::{Duration, Instant};

impl AffixScanner {
    // A single rail pair normally means a new focus. During the first
    // dual read it can instead be the same comparison card, before either
    // OCR stamp exists. Require fresh text on both sides to keep its role.
    pub(super) fn pending_comparison(&mut self, frame: &[u8], size: (usize, usize), only: RectI) -> bool {
        let [focus, worn] = &mut self.cards;
        if self.in_flight != Some((0, focus.generation))
            || focus.missed_frames != 0 || worn.missed_frames != 0
        {
            return false;
        }
        let (Some(a), Some(b)) = (&mut focus.opening, &worn.opening) else { return false };
        if !a.stable || a.attempts != 1 || a.submitted.is_none()
            || nearby(a.bounds, only, size.1) || !nearby(b.bounds, only, size.1)
            || !b.text_at(frame, size, only) || !a.text_at(frame, size, a.bounds)
        {
            return false;
        }
        // Still count a rail miss. A second miss cancels the job as usual.
        // The reply must independently prove the title and body, unshifted.
        a.worn_only_frame = true;
        true
    }

    #[cfg(test)]
    pub(super) fn observe_frame(&mut self, frame: &[u8], size: (usize, usize), equipment_tab: bool,
        cursor_x: i32, now: Instant, wheel: bool) -> bool {
        self.observe_with_probe(frame, size, equipment_tab, cursor_x, now, wheel, Default::default())
    }

    pub(super) fn observe_with_probe(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        equipment_tab: bool,
        cursor_x: i32,
        now: Instant,
        wheel: bool,
        probe: super::CardEvidence,
    ) -> bool {
        let locate_due = now >= self.next_locate;
        // Text can stay put while a slot or the compared item's art changes.
        self.comparison.observe(frame, size);
        let tracking = self.cards.iter().any(|track| track.cached.is_some());
        // The capture loop already skips duplicate frames. A replacement can
        // arrive right after delivery, before the next scheduled rail search.
        // Compare the cached text on every fresh frame before reusing it.
        let verified = self.cards.each_ref().map(|track| track.cached.as_ref().is_some_and(|card| {
            card.stamp.matches(frame, size, card.offset)
        }));
        if tracking && !locate_due && self.cards.iter().zip(verified).all(|(track, verified)| {
            track.opening.is_none() && (track.cached.is_none() || verified)
        }) {
            for (track, verified) in self.cards.iter_mut().zip(verified) {
                if verified {
                    track.missed_frames = 0;
                }
            }
            return false;
        }
        if !tracking && self.cards.iter().all(|track| track.opening.is_none())
            && !equipment_tab && !locate_due
        {
            return false;
        }

        let locate_start = self.frame_timing.as_ref().map(|_| Instant::now());
        let (mut bounds, worn_banner) = {
            let found = if wheel {
                self.locator.find_talisman(frame, size, cursor_x)
                    .filter(|cards| cards.equipped.is_none())
            } else if !equipment_tab && probe == super::CardEvidence::Absent {
                // Preserve the ordinary miss path, including revocation,
                // stamps, comparisons and the next global search deadline.
                crate::telemetry::count("card_global_excluded");
                None
            } else if !equipment_tab {
                // In combat the red vignette can erase a luminance edge.
                // Search chromatic rails as well, in a single global pass.
                let _search = crate::telemetry::span("card_global_search");
                let cards = self.locator.find_global(frame, size, cursor_x);
                if cards.is_some() { crate::telemetry::count("card_global_candidate"); }
                cards
            } else if self.focus == rune_item::Focus::Equipment {
                if self.bag_hover.cell.is_some() {
                    self.locator.find_inventory(frame, size, cursor_x)
                } else {
                    self.locator.find_equipment(frame, size, cursor_x)
                }
            } else {
                self.locator.find::<false>(frame, size, cursor_x)
            };
            let bounds = match self.focus {
                rune_item::Focus::Equipment => found.map_or([None, None], |cards| [Some(cards.hovered), cards.equipped]),
                _ => [found.and_then(|cards| self.focus.bounds(cards.hovered, size.1)), None],
            };
            let worn = matches!(bounds, [Some(_), None]) && !wheel
                && (matches!(self.focus, rune_item::Focus::Worn { .. })
                    || found.is_some_and(|cards| cards.lone_equipped_banner()));
            (bounds, worn)
        };
        if let [Some(only), None] = bounds {
            let same_worn = verified[1] && self.cards[1].cached.as_ref().is_some_and(|card| {
                card.stamp.inside(only, card.offset)
            });
            // During fade-in the comparison can be the only complete rail.
            // Never start a focus read a whole card away from a bag slot.
            let remote_comparison = equipment_tab && !wheel && self.focus == rune_item::Focus::Equipment
                && self.bag_hover.cell.is_some_and(|cell| {
                    cursor_x - (only.x + only.w) > size.1 as i32 / 4
                        && (worn_banner || rune_item::highlighted(frame, size, cell))
                });
            if same_worn || (equipment_tab && self.focus == rune_item::Focus::Equipment
                && self.pending_comparison(frame, size, only))
            {
                // A weak hovered border can leave the equipped card as the
                // only detection. Keep that card in its existing track.
                bounds = [None, Some(only)];
            } else if remote_comparison {
                bounds = [None, None];
            }
        }
        if let (Some(timing), Some(started)) = (&mut self.frame_timing, locate_start) {
            timing.locate_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
            [timing.located, timing.equipped] = bounds.map(|rect| rect.map(|r| [r.x, r.y, r.w, r.h]));
        }
        let previous = self.card_bounds();
        let previous_generation = self.cards[0].generation;
        let mut changed = false;
        for ((track, bounds), verified) in self.cards.iter_mut().zip(bounds).zip(verified) {
            changed |= track.observe(frame, size, bounds, verified, now);
        }
        // Use the same tracked rectangles for clearance and rail sampling.
        // A flickering border must not move a tooltip with stationary text.
        let tracked = self.card_bounds();
        // An equipped rail can remain visible after the focus rail fades.
        // Resolve its role first. A surviving, verified direct read does not
        // become a bag comparison just because the banner was missed once.
        self.lone_worn = matches!(tracked, [Some(_), None])
            && ((bounds[0].is_some() && worn_banner)
                || (self.lone_worn && verified[0] && previous_generation == self.cards[0].generation));
        // Freeze the source side while the same tooltip is open. In particular
        // moving the pointer over a pinned chat link must not flip its guide.
        self.opens_right = match tracked {
            [Some(item), Some(other)] => {
                self.comparison.mark_pair(self.cards[0].generation);
                self.checked_slot = None;
                Some(other.x > item.x)
            }
            [Some(item), None] if self.checked_slot.is_some_and(|check|
                check.request.generation == self.cards[0].generation
                    && check.request.span == (item.x, item.x + item.w)) =>
                self.opens_right,
            [Some(_), None] if previous[0].is_some()
                && previous_generation == self.cards[0].generation && self.opens_right.is_some() =>
                self.opens_right,
            [Some(item), None] => single_card_direction(item, cursor_x, size.0),
            _ => None,
        };
        let mut edges = crate::affix_card::body_edges(frame, size, tracked);
        if previous == tracked && verified[0] {
            if let (Some(old), Some(new)) = (self.body_edges, edges.as_mut()) {
                if old.left == new.left && old.right == new.right
                    && (old.left_top - new.left_top).abs() <= 2
                    && (old.right_top - new.right_top).abs() <= 2
                {
                    *new = old;
                }
            }
        }
        self.body_edges = edges;
        self.next_locate = now + if self.cards.iter().all(|track| {
            track.opening.is_none() && (track.cached.is_none() || track.missed_frames == 0)
        }) && self.cards.iter().any(|track| track.cached.is_some()) {
            LOCATE_WHILE_TRACKING
        } else {
            Duration::from_millis(34)
        };
        changed
    }
}
