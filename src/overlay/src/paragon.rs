//! Public frame and view types for paragon guidance. The guide coordinates page
//! state. Grid measurement, matching, motion and mark projection live separately.
use crate::build_data::{BuildData, BuildVariant, ParagonBoard};
use crate::matcher::{RectI, ViewKind};

mod boards;
mod evidence;
mod fit;
mod grid;
pub(crate) use grid::{profile_light, projection_stride};
mod guide;
mod labels;
mod marks;
mod motion;
mod node_pattern;
mod tracking;

use boards::{gate_cell, models_for, rotate, Atlas};
pub(crate) use evidence::glyph_art;
use fit::{locate_grid, match_board, refine_grid_visible};
pub use guide::ParagonGuide;
use marks::{draw_selected, rotation_hint, Placement};
use tracking::ParagonTracking;

#[cfg(test)]
use self::{
    boards::{complete_connections, connection_states, connections_verified, planned_boards, same_board},
    fit::locate, marks::draw_board, motion::{DragDisplay, NodeReference},
};
#[cfg(test)]
use std::{sync::Arc, time::{Duration, Instant}};

const SIDE: usize = 21;
const GATE: u8 = 6;
const SOCKET: u8 = 5;
const START: u8 = 7;
const SIDES: [[i32; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];
// Both rim classification and its background comparison need this margin.
const RIM_REACH: f32 = 0.52;

fn rim_covered(card: RectI, x: f32, y: f32, pitch: f32) -> bool {
    let reach = pitch * RIM_REACH;
    x + reach >= card.x as f32 && x - reach < (card.x + card.w) as f32
        && y + reach >= card.y as f32 && y - reach < (card.y + card.h) as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Node,
    Gate,
    Glyph,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct GlyphSocket {
    board: String,
    cell: [u8; 2],
}

#[derive(Debug, PartialEq)]
pub struct Mark {
    pub x: f32,
    pub y: f32,
    pub pitch: f32,
    pub kind: MarkKind,
    pub label: Option<String>,
    pub active: Option<bool>,
    socket: Option<GlyphSocket>,
    pub glyph_matched: bool,
}

impl Mark {
    pub(crate) fn stroke(&self) -> f32 {
        (self.pitch * 0.044).clamp(1.4, 3.2)
    }

    pub(crate) fn radius(&self) -> f32 {
        self.pitch * match self.kind {
            MarkKind::Node => 0.30,
            MarkKind::Glyph => 0.395,
            MarkKind::Gate => 0.475,
        }
    }

    fn ink_extent(&self) -> f32 {
        // The miter at each corner of the gate extends past the line centre.
        let edge = if self.kind == MarkKind::Gate { std::f32::consts::FRAC_1_SQRT_2 } else { 0.5 };
        self.radius() + edge * self.stroke()
    }
}

#[derive(Default, PartialEq)]
pub struct ParagonView {
    pub clip: RectI,
    pub marks: Vec<Mark>,
    pub boards: Vec<String>,
    pub needs_class_confirmation: bool,
    pub instruction: Option<String>,
    pub controls: Vec<RectI>,
    pub orientation_ok: Option<RectI>,
    // Keep the measured map fixed while the overlay catches up between captures.
    display_offset: (f32, f32),
    hover_rect: Option<RectI>,
    full_board: bool,
    portals: Vec<Portal>,
    label_boards: Vec<labels::LabelBoard>,
}

impl ParagonView {
    #[cfg(test)]
    pub(crate) fn hover_bounds(&self) -> Option<RectI> { self.hover_rect }

    pub(crate) fn waiting_for_class(field: Field) -> Self {
        Self { clip: field.clip, needs_class_confirmation: true, ..Self::default() }
    }

    // The tooltip is located after the board. Its edge can cover the outer
    // samples even when the smaller route ring remains entirely visible.
    fn mask_tooltip(&mut self, card: Option<RectI>) {
        self.hover_rect = card;
        let Some(card) = card else { return };
        self.portals.retain(|gate| !gate.covered_by(card));
        for mark in &mut self.marks {
            // Sample coordinates precede the pixel-centre offset for drawing.
            if rim_covered(card, mark.x - 0.5, mark.y - 0.5, mark.pitch) {
                mark.active = None;
                mark.glyph_matched = false;
            }
            if mark.kind == MarkKind::Gate && mark.label.is_some()
                && !self.portals.iter().any(|p| p.x + 0.5 == mark.x && p.y + 0.5 == mark.y)
            {
                mark.label = None;
            }
        }
    }

    // The picker highlights controls while the underlying nodes are dimmed.
    // The desktop and the in-game status must agree about that result.
    pub(crate) fn located(&self, width: i32, height: i32) -> bool {
        !self.controls.is_empty() || self.observed_board().is_some()
            || self.visible_marks(width, height).next().is_some()
    }

    pub fn visible_marks(
        &self,
        width: i32,
        height: i32,
    ) -> impl Iterator<Item = (&Mark, (f32, f32))> {
        self.marks
            .iter()
            .filter_map(move |mark| self.screen_position(mark, width, height).map(|p| (mark, p)))
    }

    fn screen_position(&self, mark: &Mark, width: i32, height: i32) -> Option<(f32, f32)> {
        let (x, y) = (
            mark.x + self.display_offset.0,
            mark.y + self.display_offset.1,
        );
        if x < self.clip.x as f32
            || x >= (self.clip.x + self.clip.w) as f32
            || y < self.clip.y as f32
            || y >= (self.clip.y + self.clip.h) as f32
            || (self.full_board && x > width as f32 * Field::RIGHT && y < height as f32 * Field::TOP)
        {
            return None;
        }
        if let Some(card) = self.hover_rect {
            // Captions can move independently. Never discard a visible
            // gate or glyph because its old caption position is covered.
            let radius = mark.ink_extent();
            if x + radius >= card.x as f32
                && x - radius <= (card.x + card.w) as f32
                && y + radius >= card.y as f32
                && y - radius <= (card.y + card.h) as f32
            {
                return None;
            }
        }
        Some((x, y))
    }
}

#[derive(Clone, PartialEq)]
struct Portal {
    target: String,
    side: usize,
    x: f32,
    y: f32,
    pitch: f32,
    facing: (f32, f32),
}

impl Portal {
    fn covered_by(&self, card: RectI) -> bool {
        // An exit also depends on the facing cell being visibly empty.
        rim_covered(card, self.x, self.y, self.pitch)
            || rim_covered(card, self.facing.0, self.facing.1, self.pitch)
    }
}

pub struct Frame<'a> {
    pub pixels: &'a [u8],
    pub width: usize,
    pub height: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub clip: RectI,
    pub(crate) full: bool,
}

#[derive(Clone, Copy)]
pub enum CharacterTab {
    Equipment,
    Skills(ViewKind),
    Paragon(Field),
}

impl Field {
    // Exclude the top-right controls on the expanded board, including
    // when the projection is accumulated on the capture texture.
    pub(crate) const RIGHT: f32 = 0.775;
    pub(crate) const TOP: f32 = 0.138;

    fn covers(self, x: f32, y: f32, frame: &Frame<'_>) -> bool {
        x >= self.clip.x as f32
            && y >= self.clip.y as f32
            && x < (self.clip.x + self.clip.w) as f32
            && y < (self.clip.y + self.clip.h) as f32
            && !(self.full && x > frame.width as f32 * Self::RIGHT && y < frame.height as f32 * Self::TOP)
    }
}

struct Grid {
    x: f32,
    y: f32,
    pitch: f32,
    cols: usize,
    rows: usize,
    cells: Vec<Option<Cell>>,
}

struct Alignment {
    x: f32,
    y: f32,
    step_x: f32,
    step_y: f32,
}

impl Alignment {
    fn pitch(&self) -> f32 {
        (self.step_x + self.step_y) * 0.5
    }

    fn point(&self, x: i32, y: i32) -> (f32, f32) {
        (self.x + x as f32 * self.step_x, self.y + y as f32 * self.step_y)
    }
}

#[derive(Clone, Copy)]
struct Cell {
    contrast: f32,
    presence: f32,
    blue: f32,
    gold: f32,
}

struct Rotated<'a> {
    id: &'a str,
    rotation: u8,
    cells: [u8; SIDE * SIDE],
}

type GridFit<'a> = (Alignment, Vec<Match<'a>>, Option<(i32, i32)>);

struct Match<'a> {
    x: i32,
    y: i32,
    board: &'a Rotated<'a>,
    score: f32,
}

struct PlannedBoard<'a> {
    board: &'a ParagonBoard,
    position: [i32; 2],
    neighbors: [Option<usize>; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Gate {
    Empty,
    Inactive,
    Active,
    Unknown,
}

impl Gate {
    fn active(self) -> Option<bool> {
        match self {
            Self::Active => Some(true),
            Self::Inactive => Some(false),
            Self::Empty | Self::Unknown => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConnectionState {
    Unknown,
    Aligned,
    Linked,
    Empty,
    Pending(bool),
    Conflict,
}

impl Frame<'_> {
    // Sample the playfield itself. The mouse can complete a short drag between
    // two captured frames, and wheel zoom has no pressed-button state.
    fn board_stamp(&self, field: Field) -> [u8; 512] {
        self.panel_stamp(field.clip)
    }

    pub(crate) fn panel_stamp(&self, clip: RectI) -> [u8; 512] {
        std::array::from_fn(|i| {
            let x = clip.x + (2 * (i as i32 % 32) + 1) * clip.w / 64;
            let y = clip.y + (2 * (i as i32 / 32) + 1) * clip.h / 32;
            self.neutral(x as usize, y as usize)
        })
    }

    fn neutral(&self, x: usize, y: usize) -> u8 {
        let i = (y * self.width + x) * 4;
        // A saturated red particle has little energy in green and blue.
        self.pixels[i].min(self.pixels[i + 1])
    }

    fn rgb(&self, x: usize, y: usize) -> (f32, f32, f32) {
        let offset = (y * self.width + x) * 4;
        (
            self.pixels[offset + 2] as f32,
            self.pixels[offset + 1] as f32,
            self.pixels[offset] as f32,
        )
    }

    #[cfg(test)]
    pub fn character_tab(&self) -> Option<CharacterTab> {
        self.tree_tab(true)
            .or_else(|| self.tree_tab(false))
            .or_else(|| self.equipment_tab(Default::default()))
    }

    // The selected red tab remains fixed while the canvas moves or zooms.
    pub fn tree_tab(&self, full: bool) -> Option<CharacterTab> {
        self.tree_tab_at(full, crate::capture::prompts::Strip::Absent)
    }

    pub(crate) fn tree_tab_at(
        &self,
        full: bool,
        strip: crate::capture::prompts::Strip,
    ) -> Option<CharacterTab> {
        if !crate::ui_layout::valid(self) {
            return None;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        // SkillTree_Paragon_Tabs is centered between its own triggers.
        // Do not move its labels by the main navigation's shoulder offset.
        let mid = strip.center().map_or(w - h * 0.32, |p| p.0);
        let (paragon_x, skills_x, y) = if full {
            (w * 0.5 + h * 0.044, w * 0.5 - h * 0.035, h * 0.040)
        } else {
            (mid + h * 0.040, mid - h * 0.040, h * 0.101)
        };
        let tab_highlight = |x| {
            let edge = h * 0.028;
            self.tab_red(x, y)
                .max(self.tab_red(x - edge, y))
                .max(self.tab_red(x + edge, y))
        };
        let paragon = tab_highlight(paragon_x);
        let skills = tab_highlight(skills_x);
        if skills >= 35.0 && skills - paragon >= 27.0 {
            return crate::ui_layout::tree_tabs(self, full, true, mid).then_some(CharacterTab::Skills(
                if full { ViewKind::Fullscreen } else { ViewKind::Panel }));
        }
        if paragon < 35.0 || paragon - skills < 27.0 || !crate::ui_layout::tree_tabs(self, full, false, mid) {
            return None;
        }
        let (left, top, right, bottom) = if full {
            (h * 0.364, h * 0.070, w * 0.992, h * 0.941)
        } else {
            (w - h * 0.625, h * 0.218, w - h * 0.021, h * 0.788)
        };
        Some(CharacterTab::Paragon(Field {
            full,
            clip: RectI {
                x: left.round() as i32,
                y: top.round() as i32,
                w: (right - left).round() as i32,
                h: (bottom - top).round() as i32,
            },
        }))
    }

    pub(crate) fn equipment_tab(
        &self,
        nav: crate::capture::prompts::Strip,
    ) -> Option<CharacterTab> {
        use crate::capture::prompts::Strip;
        if self.width < 300
            || self.height < 220
            || self.pixels.len() != self.width * self.height * 4
        {
            return None;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let (first, second, y) = match nav {
            Strip::Xbox([lb, rb]) => {
                let s = h / 1200.;
                let first = nav.first_icon(self.height)?;
                (
                    first,
                    first + 63. * s,
                    (lb.center().1 + rb.center().1) * 0.5,
                )
            }
            Strip::Uncertain => return None,
            Strip::Absent => (w - h * 0.237, w - h * 0.185, h * 0.028),
        };
        let equipment = self.tab_red(first, y);
        let next_tab = self.tab_red(second, y);
        (equipment >= 35.0 && equipment - next_tab >= 27.0).then_some(CharacterTab::Equipment)
    }

    // CraftingBannerStack and StashBannerStack both place the local action
    // before InventoryJump. Their widths vary with the labels. Only a
    // selected plate can establish which pane owns the controller focus.
    pub(crate) fn controller_source_left(&self, strip: crate::capture::prompts::Strip) -> Option<bool> {
        let crate::capture::prompts::Strip::Xbox([lb, rb]) = strip else { return None };
        let (left, ly) = lb.center();
        let (right, ry) = rb.center();
        let inset = (right - left) * 0.25;
        let y = (ly + ry) * 0.5;
        let action = self.tab_red(left + inset, y);
        let inventory = self.tab_red(right - inset, y);
        (action.max(inventory) >= 35. && (action - inventory).abs() >= 27.)
            .then_some(action > inventory)
    }

    pub(crate) fn tab_red(&self, x: f32, y: f32) -> f32 {
        let mut total = 0.0;
        for row in -4..=4 {
            for col in -8..=8 {
                let px = (x + col as f32 * self.height as f32 / 700.0).round() as usize;
                let py = (y + row as f32 * self.height as f32 / 460.0).round() as usize;
                if px < self.width && py < self.height {
                    let (r, g, b) = self.rgb(px, py);
                    total += (r - g.max(b)).max(0.0);
                }
            }
        }
        total / 153.0
    }
}

#[cfg(test)]
mod platform_replay;
#[cfg(test)]
mod tests;
