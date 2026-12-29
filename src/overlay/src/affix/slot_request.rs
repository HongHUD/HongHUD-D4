//! Bind expansion direction to the observed source of this exact single card.
use super::{slot_icon, BodyEdges, RectI};

#[derive(Clone, Copy)]
pub(super) struct SlotCheck {
    pub(super) request: SlotRequest,
    waiting_for_body: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SlotRequest {
    pub(super) generation: u64,
    target: usize,
    input: crate::scene::PanelInput,
    pub(super) span: (i32, i32),
}

impl SlotRequest {
    pub(crate) fn new(generation: u64, target: usize, input: crate::scene::PanelInput,
                      bounds: [Option<RectI>; 2]) -> Option<Self> {
        use crate::scene::PanelInput::{KeyboardMouse, Xbox};
        let [Some(item), None] = bounds else { return None };
        matches!(input, KeyboardMouse | Xbox).then_some(Self {
            generation, target, input, span: (item.x, item.x + item.w),
        })
    }

    pub(super) fn single_body(self, height: usize, anchor: Option<(BodyEdges, RectI)>) -> Option<BodyEdges> {
        let (rails, crop) = anchor?;
        ((crop.x, crop.x + crop.w) == self.span && slot_icon::single_body(height, rails, crop))
            .then_some(rails)
    }

    pub(super) fn needs_probe(self, checked: Option<SlotCheck>, height: usize, anchor: Option<(BodyEdges, RectI)>) -> bool {
        // A missing rail can become measurable on a later capture. Ask for
        // fresh slot evidence once, never reuse a rectangle from that gap.
        match checked {
            Some(check) if check.request == self =>
                check.waiting_for_body && self.single_body(height, anchor).is_some(),
            _ => true,
        }
    }

    pub(super) fn checked(self, height: usize, anchor: Option<(BodyEdges, RectI)>, direction: Option<bool>) -> SlotCheck {
        SlotCheck {
            request: self,
            waiting_for_body: direction.is_none() && self.single_body(height, anchor).is_none(),
        }
    }

    pub(super) fn direction(self, [x, _, w, _]: [i32; 4], body: Option<BodyEdges>,
                 previous: Option<bool>) -> Option<bool> {
        // The padded OCR crop identifies the request, but can extend into
        // its own focus frame. A reliable single body takes precedence on
        // both sides. Without it, require independent source evidence.
        let (left, right) = match body {
            Some(rails) => (rails.left, rails.right),
            None if previous.is_some() => self.span,
            None => return None,
        };
        if x + w <= left { Some(true) }
        else if x >= right { Some(false) }
        else { None }
    }

    pub(crate) fn matching_icon(self, frame: &crate::paragon::Frame<'_>,
                                anchor: Option<(BodyEdges, RectI)>) -> Option<slot_icon::Match> {
        let (rails, card) = anchor?;
        if (card.x, card.x + card.w) != self.span { return None; }
        slot_icon::find(frame, rails, card)
    }

    pub(crate) fn resolve(self, slot: crate::capture::SlotObservation, previous: Option<bool>,
                          frame: &crate::paragon::Frame<'_>, anchor: Option<(BodyEdges, RectI)>)
                          -> (Option<bool>, Option<slot_icon::Match>) {
        use crate::capture::SlotObservation;
        let body = self.single_body(frame.height, anchor);
        match slot {
            SlotObservation::Found(rect) => (self.direction(rect, body, previous), None),
            SlotObservation::Absent if previous.is_none() => {
                let icon = self.matching_icon(frame, anchor);
                (icon.and_then(|m| self.direction(m.bounds, body, previous)), icon)
            }
            _ => (previous, None),
        }
    }
}

// The locator pads its crop by four samples per side. Only an origin
// outside the card body can establish the expansion direction.
pub(crate) fn single_card_direction(item: RectI, source_x: i32, width: usize) -> Option<bool> {
    if source_x < 0 || source_x as usize >= width { return None; }
    let padding = item.w / 32;
    if source_x <= item.x + padding {
        Some(true)
    } else if source_x >= item.x + item.w - padding {
        Some(false)
    } else {
        None
    }
}
