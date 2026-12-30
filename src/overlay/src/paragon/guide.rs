//! Coordinate background search, visibility and the board-picker lifecycle.
use super::{
    draw_selected, gate_cell, locate_grid, match_board, models_for, refine_grid_visible, Alignment,
    Atlas, BuildData, BuildVariant, Field, Frame, Gate, Grid, GridFit, Match, ParagonTracking,
    ParagonView, Placement, Portal, RectI, Rotated, SIDE, SIDES,
};
use crate::background::{Background, SearchBackoff};
use crate::build_data::{ParagonBoard, ParagonConnection};
use super::evidence::{glyph_matches, GlyphStamp};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod compact;
mod picker;
mod preview_tracking;
mod reader;
mod tooltip;

use picker::{
    area, controller_portal, modal, preview_field, preview_model, preview_parent,
    preview_title_covers, PreviewConnection,
};
use preview_tracking::{PreviewMask, PreviewTrack};
use reader::{title_matches, NameReader};
use tooltip::{board_tooltip, hover_card};

#[cfg(test)]
use self::{picker::square_preview, reader::NameJob};
#[cfg(test)]
use crate::native_ocr::OcrWorker;
#[cfg(test)]
use std::{path::PathBuf, sync::mpsc::{self, Receiver, SyncSender}, thread};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modal {
    Picker {
        name: RectI,
        preview: RectI,
        controller: bool,
    },
    Preview {
        rotate: RectI,
        attach: Option<RectI>,
    },
}

struct GridSolution {
    alignment: Alignment,
    matches: Vec<(i32, i32, String, u8, f32)>,
    origin: Option<(i32, i32)>,
}

struct PreviewSolution {
    board: String,
    rotation: u8,
    x: f32,
    y: f32,
    pitch: f32,
}

enum Solution {
    Grid(Option<GridSolution>),
    Controller(Option<Portal>),
    Preview(Option<PreviewSolution>),
}

impl Solution {
    fn found(&self) -> bool {
        match self {
            Self::Grid(result) => result.is_some(),
            Self::Controller(result) => result.is_some(),
            Self::Preview(result) => result.is_some(),
        }
    }
}

pub(super) struct ParagonSearch {
    worker: Background<Solution>,
    backoff: SearchBackoff,
    build: Arc<BuildData>,
    variant: usize,
    scene: Option<(Field, Option<Modal>)>,
    stamp: Option<[u8; 512]>,
    result: Option<Solution>,
}

impl ParagonSearch {
    fn invalidate(&mut self) {
        self.worker.invalidate();
        self.backoff.reset();
        self.scene = None;
        self.stamp = None;
        self.result = None;
    }

    fn observe(&mut self, frame: &Frame<'_>, field: Field, modal: Option<Modal>) {
        let stamp = frame.board_stamp(field);
        if self.scene != Some((field, modal)) || self.stamp.is_some_and(|prior| {
            prior.iter().zip(stamp).filter(|(a, b)| a.abs_diff(*b) > 14).count() >= 25
        }) {
            self.invalidate();
        }
        self.scene = Some((field, modal));
    }

    fn poll(&mut self) {
        if let Some(result) = self.worker.poll() {
            if result.found() {
                self.backoff.reset();
            } else {
                self.backoff.failed(Instant::now());
            }
            self.result = Some(result);
        }
    }

    fn submit(
        &mut self,
        input: &impl crate::capture::FrameSource,
        stamp_field: Field,
        stage: &'static str,
        solve: impl FnOnce(&Frame<'_>, &BuildData, &BuildVariant) -> Solution + Send + 'static,
    ) {
        if !self.worker.ready() || !self.backoff.ready(Instant::now()) {
            return;
        }
        let frame = input.frame();
        self.stamp = Some(frame.board_stamp(stamp_field));
        let start = crate::telemetry::start();
        let (width, height) = (frame.width, frame.height);
        let pixels = input.snapshot("snapshot_paragon_shared");
        crate::telemetry::elapsed("paragon_dispatch_share", start);
        let build = self.build.clone();
        let variant = self.variant;
        self.worker.submit(move |_| {
            let _solve = crate::telemetry::span(stage);
            solve(&Frame { pixels: &pixels, width, height }, &build, &build.variants[variant])
        });
    }

    pub(super) fn submit_grid(
        &mut self,
        input: &impl crate::capture::FrameSource,
        field: Field,
        atlas: Option<Arc<Atlas>>,
        profile: Option<&Arc<crate::capture::panels::Projection>>,
    ) {
        let profile = profile.cloned();
        self.submit(
            input,
            field,
            "paragon_grid_solve",
            move |frame, build, _| {
                let solution = frame
                    .projected_grid(field, profile.as_deref())
                    .and_then(|grid| {
                        let models = models_for(build);
                        let (alignment, matches, origin) =
                            locate_grid(frame, field, &models, &grid, atlas.as_deref())?;
                        let matches = matches
                            .into_iter()
                            .map(|m| (m.x, m.y, m.board.id.to_owned(), m.board.rotation, m.score))
                            .collect();
                        Some(GridSolution {
                            alignment,
                            matches,
                            origin,
                        })
                    });
                Solution::Grid(solution)
            },
        );
    }

    pub(super) fn take_grid<'a>(&mut self, models: &'a [Rotated<'a>]) -> Option<GridFit<'a>> {
        let Some(Solution::Grid(Some(solution))) = self.result.take() else { return None; };
        let matches = solution.matches.into_iter().filter_map(|(x, y, id, rotation, score)| {
            let board = models.iter().find(|model| model.id == id && model.rotation == rotation)?;
            Some(Match { x, y, board, score })
        }).collect();
        Some((solution.alignment, matches, solution.origin))
    }

    fn controller(&mut self, input: &impl crate::capture::FrameSource, field: Field, due: bool) -> Option<Portal> {
        if let Some(Solution::Controller(portal)) = self.result.take() {
            return portal;
        }
        if due {
            self.submit(input, field, "paragon_controller_solve", move |frame, build, variant| {
                Solution::Controller(controller_portal(frame, field, build, variant))
            });
        }
        None
    }

    fn preview<'a>(
        &mut self,
        input: &impl crate::capture::FrameSource,
        field: Field,
        cursor: (f32, f32),
        models: &'a [Rotated<'a>],
    ) -> Option<(&'a Rotated<'a>, f32, f32, f32)> {
        if let Some(Solution::Preview(pose)) = self.result.take() {
            let pose = pose?;
            let model = models.iter().find(|m| m.id == pose.board && m.rotation == pose.rotation)?;
            return Some((model, pose.x, pose.y, pose.pitch));
        }
        self.submit(input, field, "paragon_preview_solve", move |frame, build, _| {
            let mask = PreviewMask::new(frame, cursor);
            let models = models_for(build);
            Solution::Preview(preview_model(frame, &models, &mask).map(|(model, x, y, pitch)| {
                PreviewSolution { board: model.id.to_owned(), rotation: model.rotation, x, y, pitch }
            }))
        });
        None
    }
}

pub struct ParagonGuide {
    tracking: ParagonTracking,
    search: Option<ParagonSearch>,
    left_pressed: bool,
    refund_pressed: bool,
    reader: NameReader,
    reading_glyph: Option<GlyphStamp>,
    confirmed_glyphs: Vec<GlyphStamp>,
    last_portals: Vec<Portal>,
    last_cursor: (f32, f32),
    source: Option<Portal>,
    modal_open: bool,
    picker_controller: Option<bool>,
    missing_since: Option<Instant>,
    portals_seen: Option<Instant>,
    next_controller_scan: Option<Instant>,
    preview_control: Option<RectI>,
    preview_track: Option<PreviewTrack>,
}

impl ParagonGuide {
    pub fn new(data: &Path) -> Self {
        Self::with_reader(NameReader::new(data.join("assets/ocr")))
    }

    fn with_reader(reader: NameReader) -> Self {
        Self {
            tracking: ParagonTracking::default(),
            search: None,
            left_pressed: false,
            refund_pressed: false,
            reader,
            reading_glyph: None,
            confirmed_glyphs: Vec::new(),
            last_portals: Vec::new(),
            last_cursor: (0.0, 0.0),
            source: None,
            modal_open: false,
            picker_controller: None,
            missing_since: None,
            portals_seen: None,
            next_controller_scan: None,
            preview_control: None,
            preview_track: None,
        }
    }

    pub fn enable_background(&mut self, build: Arc<BuildData>, variant: usize) -> std::io::Result<()> {
        self.search = Some(ParagonSearch {
            worker: Background::new("paragon-search")?,
            backoff: SearchBackoff::default(),
            build,
            variant,
            scene: None,
            stamp: None,
            result: None,
        });
        Ok(())
    }

    pub fn set_context(&mut self, build: &Arc<BuildData>, variant: usize) {
        if let Some(search) = &mut self.search {
            if !Arc::ptr_eq(&search.build, build) || search.variant != variant {
                search.invalidate();
                search.build = build.clone();
                search.variant = variant;
                self.tracking.clear();
                self.invalidate_glyphs();
                self.clear_modal();
            }
        }
    }

    pub fn poll_background(&mut self) {
        self.reader.poll();
        if let Some(search) = &mut self.search {
            search.poll();
        }
    }

    #[cfg(test)]
    pub(crate) fn pending_picker_title(&self) -> bool {
        self.picker_controller.is_some() && self.reader.running
    }

    fn invalidate_glyphs(&mut self) {
        self.confirmed_glyphs.clear();
        if self.reading_glyph.take().is_some() {
            self.reader.invalidate();
        }
    }

    fn check_glyph(&mut self, frame: &Frame<'_>, cursor: (f32, f32), view: &mut ParagonView) {
        let (w, h) = (frame.width as i32, frame.height as i32);
        self.confirmed_glyphs.retain(|proof| view.visible_marks(w, h).any(|(m, _)| proof.matches(m, frame)));
        let mut reading = false;
        for i in 0..view.marks.len() {
            let mark = &view.marks[i];
            if mark.kind != super::MarkKind::Glyph || view.screen_position(mark, w, h).is_none() {
                continue;
            }
            let mark = &mut view.marks[i];
            mark.glyph_matched = self.confirmed_glyphs.iter().any(|proof| proof.matches(mark, frame));
            let Some(card) = view.hover_rect.filter(|_| mark.glyph_under_pointer(frame, cursor)) else {continue};
            let Some((socket, name)) = mark.glyph_key() else { continue };
            // Read only the title. The body can mention another glyph or a bonus.
            let x = card.x.max(0);
            let y = card.y.max(0);
            let w = (card.x + card.w).min(frame.width as i32) - x;
            let h = (card.y + card.h).min(frame.height as i32).min(y + frame.height as i32 / 16) - y;
            if w <= 0 || h <= 0 {continue;}
            reading = true;
            let crop = RectI {x, y, w, h};
            // Several slots may show the same artwork and title. Tie an
            // in-flight read to this board, cell, pose and socket image too.
            if !self.reading_glyph.as_ref().is_some_and(|stamp| stamp.matches(mark, frame)) {
                self.reader.invalidate();
                self.reading_glyph = Some(GlyphStamp::new(socket, name, mark, frame));
            }
            let matched = self.reader.title(frame, crop, name, false).is_some_and(|s| glyph_matches(s, name));
            if matched && !mark.glyph_matched {
                self.confirmed_glyphs.push(GlyphStamp::new(socket, name, mark, frame));
            } else if !matched && mark.glyph_matched {
                // A new title awaiting OCR no longer confirms an older match.
                self.confirmed_glyphs.retain(|stamp| stamp.socket != *socket);
            }
            mark.glyph_matched = matched;
        }
        if !reading && self.reading_glyph.take().is_some() { self.reader.invalidate(); }
    }

    pub fn invalidate_background(&mut self) {
        self.invalidate_glyphs();
        self.reader.invalidate();
        if let Some(search) = self.search.as_mut().filter(|search| search.scene.is_some()) {
            search.invalidate();
        }
    }

    pub fn clear(&mut self) {
        self.invalidate_background();
        self.tracking.clear();
        self.left_pressed = false;
        self.refund_pressed = false;
        self.clear_modal();
    }

    fn clear_modal(&mut self) {
        if self.reading_glyph.is_none() { self.reader.invalidate(); }
        self.last_portals.clear();
        self.source = None;
        self.modal_open = false;
        self.picker_controller = None;
        self.missing_since = None;
        self.portals_seen = None;
        self.next_controller_scan = None;
        self.preview_control = None;
        self.preview_track = None;
    }

    pub fn needs_update(&self) -> bool {
        self.reader.needs_update()
            || self.search.as_ref().is_some_and(|search| search.result.is_some())
            || self.tracking.settle_at.is_some_and(|time| Instant::now() >= time)
    }

    pub fn fading(&mut self, cursor: (f32, f32)) -> bool {
        self.preview_control.is_some_and(|rect| {
            let (x, y) = cursor;
            x >= rect.x as f32
                && x < (rect.x + rect.w) as f32
                && y >= rect.y as f32
                && y < (rect.y + rect.h) as f32
        }) && self
            .missing_since
            .get_or_insert_with(Instant::now)
            .elapsed()
            < Duration::from_secs(2)
    }

    pub fn modal_field(frame: &Frame<'_>) -> Option<Field> {
        if frame.width < 300
            || frame.height < 220
            || frame.pixels.len() != frame.width * frame.height * 4
        {
            return None;
        }
        let field = Field {
            full: true,
            clip: RectI {
                x: (frame.height as f32 * 0.364).round() as i32,
                y: (frame.height as f32 * 0.070).round() as i32,
                w: (frame.width as f32 * 0.992 - frame.height as f32 * 0.364).round() as i32,
                h: (frame.height as f32 * 0.871).round() as i32,
            },
        };
        modal(frame, field).map(|_| field)
    }

    pub fn set_composited(&mut self, composited: bool) {
        self.tracking.composited = composited;
    }

    pub fn refresh_display(&mut self, view: &mut ParagonView, cursor: (f32, f32), down: bool) -> bool {
        self.tracking.refresh_display(view, cursor, down, Instant::now())
    }

    pub(crate) fn wants_gpu(&self, now: Instant) -> bool {
        self.search
            .as_ref()
            .is_some_and(|s| s.worker.ready() && s.result.is_none() && s.backoff.ready(now))
            && !self.modal_open
            && self.tracking.pose.is_none()
            && !self.left_pressed
    }

    #[cfg(test)]
    pub fn update(
        &mut self,
        input: &impl crate::capture::FrameSource,
        field: Field,
        build: &BuildData,
        variant: &BuildVariant,
        confirmed: bool,
        cursor: (f32, f32),
        left_pressed: bool,
    ) -> ParagonView {
        self.update_with_gpu(input, field, build, variant, confirmed, cursor, left_pressed, None)
    }

    pub fn update_with_gpu(
        &mut self,
        input: &impl crate::capture::FrameSource,
        field: Field,
        build: &BuildData,
        variant: &BuildVariant,
        confirmed: bool,
        cursor: (f32, f32),
        left_pressed: bool,
        evidence: Option<&crate::capture::panels::Evidence>,
    ) -> ParagonView {
        let frame = input.frame();
        let profile = evidence.and_then(|ev| ev.projection((frame.width, frame.height), field));
        if !confirmed {
            self.clear();
            return ParagonView::waiting_for_class(field);
        }
        if !build.paragon_catalog_complete || !(variant.paragon_topology_complete || variant.paragon_partial) {
            self.clear();
            return ParagonView { clip: field.clip, ..ParagonView::default() };
        }
        if left_pressed && !self.left_pressed {
            let (w, h) = (frame.width as f32, frame.height as f32);
            let x = if field.full { w * 0.5 } else { w - h * 0.319 };
            self.refund_pressed = (cursor.0 - x).abs() <= h * 0.092
                && (cursor.1 - h * 0.972).abs() <= h * 0.027;
        }
        self.left_pressed = left_pressed;
        let mode = modal(frame, field);
        if mode.is_some() || left_pressed { self.invalidate_glyphs(); }
        if self.reading_glyph.is_none() && !matches!(mode, Some(Modal::Picker { .. })) {
            self.reader.invalidate();
        }
        if let Some(search) = &mut self.search {
            search.observe(frame, field, mode);
        }
        // A disconnected layout cannot anchor an atlas or suggest the next gate.
        // Use only directly recognized boards, with a live rim check on each node.
        if variant.paragon_partial {
            let mut result = ParagonView { clip: field.clip, full_board: field.full, ..Default::default() };
            if mode.is_some() || left_pressed || self.refund_pressed {
                self.refund_pressed = false;
                self.invalidate_background();
                return result;
            }
            let Some(search) = &mut self.search else { return result };
            let Some(Solution::Grid(Some(grid))) = &search.result else {
                search.submit_grid(input, field, None, profile);
                self.invalidate_glyphs();
                return result;
            };
            let models = models_for(build);
            let pitch = grid.alignment.pitch();
            for &(x, y, ref id, rotation, score) in &grid.matches {
                if grid.matches.iter().filter(|m| m.2 == *id).count() != 1 { continue; }
                let Some(model) = models.iter().find(|m| m.id == id && m.rotation == rotation) else { continue };
                let matched = Match { x, y, board: model, score };
                let board = variant.paragon.iter().find(|b| b.id == *id);
                result.record_board(build, &matched, &grid.alignment, board, board.is_some());
                let Some(board) = board else { continue };
                if board.rotation != rotation {
                    result.instruction = Some(super::rotation_hint(&build.paragon_boards[id].name,
                        (board.rotation + 4 - rotation) % 4));
                    continue;
                }
                let before = result.marks.len();
                draw_selected(frame, field, board, &matched, &grid.alignment, &mut result.marks, Placement::Attached,
                    |x, y, kind| kind != super::MarkKind::Gate && frame.shows_rim(x, y, pitch, false, field),
                    |_, _, _, _| None);
                if result.marks.len() > before {
                    result.boards.push(build.paragon_boards[id].name.clone());
                }
            }
            result.mask_tooltip(board_tooltip(frame, field, cursor, &result));
            self.check_glyph(frame, cursor, &mut result);
            return result;
        }
        let Some(mode) = mode else {
            if self.fading(cursor) {
                return ParagonView {
                    clip: field.clip,
                    ..ParagonView::default()
                };
            }
            if self.refund_pressed {
                self.invalidate_background();
                self.tracking.clear();
                self.clear_modal();
                self.refund_pressed = left_pressed;
                if left_pressed {
                    return ParagonView { clip: field.clip, ..ParagonView::default() };
                }
            }
            let mut result = self.tracking.view_with_background(
                input, field, build, variant, confirmed, (cursor, left_pressed), self.search.as_mut(), profile,
            );
            result.mask_tooltip(board_tooltip(frame, field, cursor, &result));
            if let Some(card) = result.hover_rect {
                self.last_portals.retain(|gate| !gate.covered_by(card));
            }
            let portal_expired = self
                .portals_seen
                .is_none_or(|time| time.elapsed() >= Duration::from_secs(2));
            if self.modal_open || portal_expired || !result.portals.is_empty() {
                self.clear_modal();
                self.last_portals.clone_from(&result.portals);
                if !self.last_portals.is_empty() {
                    self.portals_seen = Some(Instant::now());
                }
            }
            self.last_cursor = cursor;
            if !left_pressed { self.check_glyph(frame, cursor, &mut result); }
            return result;
        };
        self.missing_since = None;
        let mut result = ParagonView {
            clip: field.clip,
            ..ParagonView::default()
        };
        if let Modal::Picker { controller, .. } = mode {
            // A mouse gate is under the pointer. A controller gate is at
            // screen centre. A matching board name cannot transfer that proof.
            if self.picker_controller.is_some_and(|old| old != controller) {
                self.clear_modal();
            }
            self.picker_controller = Some(controller);
        }
        if !self.modal_open {
            self.tracking.clear();
            self.modal_open = true;
            if let Modal::Picker { controller: false, .. } = mode {
                let source = |(x, y): (f32, f32)| {
                    self.last_portals
                        .iter()
                        .find(|gate| (gate.x - x).hypot(gate.y - y) < gate.pitch * 0.54)
                };
                self.source = source(cursor).or_else(|| source(self.last_cursor)).cloned();
            }
        }
        if matches!(mode, Modal::Picker { controller: true, .. }) && self.source.is_none() {
            let now = Instant::now();
            let due = self.next_controller_scan.is_none_or(|time| now >= time);
            self.source = if let Some(search) = &mut self.search {
                search.controller(input, field, due)
            } else if due {
                controller_portal(frame, field, build, variant)
            } else {
                None
            };
            if due {
                self.next_controller_scan = Some(now + Duration::from_millis(250));
            }
        }
        self.preview_control = match mode {
            Modal::Picker { preview, .. } => Some(preview),
            Modal::Preview { .. } => None,
        };
        let target = self.source.as_ref().and_then(|source| {
            variant
                .paragon
                .iter()
                .find(|board| board.id == source.target)
        });
        match mode {
            Modal::Picker {
                name: title,
                preview,
                controller,
            } => {
                self.preview_track = None;
                let Some(target) = target else {
                    self.reader.invalidate();
                    result.instruction = Some("从配装高亮的关口打开选盘".into());
                    return result;
                };
                let name = &build.paragon_boards[&target.id].name;
                let matches = self
                    .reader
                    .title(frame, title, &target.id, controller)
                    .is_some_and(|text| title_matches(text, name));
                if matches {
                    result.controls.extend([title, preview]);
                    result.instruction = Some(if controller { format!("已选中「{name}」，按 Y 预览") }
                        else { format!("已选中「{name}」，点击预览") });
                } else {
                    result.instruction = Some(format!("切换面板，选择「{name}」"));
                }
            }
            Modal::Preview { rotate, attach } => {
                let models = models_for(build);
                let mask = PreviewMask::new(frame, cursor);
                result.clip = mask.field.clip;
                result.hover_rect = mask.card;
                let tracked = self.preview_track.as_mut().and_then(|track| {
                    let model = models.iter().find(|m| m.id == track.board && m.rotation == track.rotation)?;
                    let (x, y, pitch) = track.follow(frame, &mask, left_pressed, model)?;
                    Some((model, x, y, pitch))
                });
                let pose = tracked.or_else(|| {
                    let (model, x, y, pitch) = if let Some(search) = &mut self.search {
                        search.preview(input, field, cursor, &models)?
                    } else {
                        let _solve = crate::telemetry::span("paragon_preview_solve");
                        preview_model(frame, &models, &mask)?
                    };
                    self.preview_track = Some(PreviewTrack::seed(frame, &mask, model, x, y, pitch));
                    Some((model, x, y, pitch))
                });
                let Some((model, x, y, pitch)) = pose else {
                    result.instruction = Some("等待识别预览盘面，请露出盘边并移开节点提示".into());
                    return result;
                };
                let alignment = Alignment { x, y, step_x: pitch, step_y: pitch };
                let matched = Match { x: 0, y: 0, board: model, score: 0.0 };
                let listed = variant.paragon.iter().find(|board| board.id == model.id);
                result.record_board(build, &matched, &alignment, target.or(listed), listed.is_some());
                if let Some(target) = target.filter(|target| model.id != target.id) {
                    result.instruction = Some(format!(
                        "当前是「{}」，请选择「{name}」",
                        build.paragon_boards[model.id].name,
                        name = build.paragon_boards[&target.id].name,
                    ));
                    return result;
                }
                let Some(target) = target.or(listed) else {
                    result.instruction = Some(format!(
                        "「{}」不在当前配装中",
                        build.paragon_boards[model.id].name
                    ));
                    return result;
                };
                let name = &build.paragon_boards[&target.id].name;
                let turns = (target.rotation + 4 - model.rotation) % 4;
                let preview_field = mask.field;
                // Once the layout is matched, the guide supplies every cell.
                // Fog may hide individual rims in either half of the preview.
                let highlight = |result: &mut ParagonView, board, matched: &Match<'_>, placement| {
                    result.reserve_board(matched, &alignment);
                    draw_selected(frame, preview_field, board, matched, &alignment, &mut result.marks, placement,
                        |x, y, _| !preview_title_covers(frame, x, y), |_, _, _, _| None);
                };
                if turns == 0 {
                    result.orientation_ok = Some(rotate);
                    highlight(&mut result, target, &matched, Placement::Preview);
                }
                if turns != 0 {
                    result.controls.push(rotate);
                    result.instruction = Some(super::rotation_hint(name, turns));
                }
                // For a board with multiple entrances use only the observed
                // source portal. Selecting the first link can suggest a wrong gate.
                let link = target.connection.as_ref().or_else(|| {
                    let source = self.source.as_ref()?;
                    target.connections.iter().find(|link| source.target == target.id &&
                        SIDES.get(source.side) == Some(&link.direction))
                });
                let Some(link) = link else {
                    return result;
                };
                let Some(side) = SIDES.iter().position(|&side| side == link.direction) else {
                    return result;
                };
                let from_source = self.source.as_ref().is_some_and(|source| source.side == side && source.target == target.id);
                let track = self.preview_track.as_mut().unwrap();
                let existing = preview_parent(frame, &mask, &models, variant, link, &alignment,
                    from_source || variant.paragon.iter().any(|b| b.id == link.parent && track.has_parent(b)));
                track.set_parent(frame, &mask, existing.as_ref().map(|(_, matched)| matched), &alignment);
                // A remembered portal can anchor the preview geometry but
                // cannot prove which parent nodes are visible in this frame.
                let parent_match = existing.as_ref().filter(|(_, m)| m.score > 0.0);
                if let Some((board, matched)) = parent_match {
                    result.record_board(build, matched, &alignment, Some(board), true);
                    highlight(&mut result, board, matched, Placement::Attached);
                    result.mask_tooltip(mask.card);
                }
                if turns > 0 { return result; }
                let [dx, dy] = SIDES[side];
                let (gx, gy) = gate_cell((side + 2) % SIDES.len());
                let gate = (x + (gx - dx) as f32 * pitch, y + (gy - dy) as f32 * pitch);
                let parent = if mask.visible(frame, gate.0, gate.1, pitch * super::RIM_REACH) {
                    frame.gate(gate, pitch, preview_field)
                } else { Gate::Unknown };
                let confirmed = parent_match.is_some();
                result.instruction = Some(match PreviewConnection::observe(parent, confirmed, attach.is_some()) {
                    PreviewConnection::CheckGate => format!("「{name}」已识别，等待确认预览接门"),
                    PreviewConnection::CheckParent => format!("「{name}」方向正确，移动视图露出相邻盘以确认接入"),
                    PreviewConnection::Unlock => format!("「{name}」方向正确，先解锁连接关口"),
                    PreviewConnection::CheckButton => format!("「{name}」方向和接门一致，等待确认「附接面板」按钮"),
                    PreviewConnection::Attach => {
                        result.controls.extend(attach);
                        format!("「{name}」方向和接门一致，可选择「附接面板」")
                    }
                });
            }
        }
        result
    }
}

#[cfg(test)]
mod preview_replay;
#[cfg(test)]
mod tests;
