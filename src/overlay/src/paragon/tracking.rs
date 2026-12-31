//! Lifetime of one paragon tracking session. Reject stale fits, and publish only
//! marks whose board identity and connection evidence are still valid.
use super::{
    boards::{complete_connections, connections_verified, observe_connections, planned_boards, same_board},
    fit::{match_visible_slots, refine_grid}, guide, locate_grid, marks::draw_board, models_for,
    motion::{DragDisplay, NodeReference}, Alignment, Atlas, BuildData, BuildVariant, ConnectionState,
    Field, Frame, Match, ParagonView, PlannedBoard, Rotated, ViewKind, SIDE,
};
use crate::matcher::MatchResult;
use crate::motion::TreeMotion;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct ParagonTracking {
    // A real board can be visible even when no guide board anchors the map.
    unplaced: Option<(Alignment, NodeReference)>,
    atlas: Option<Arc<Atlas>>,
    pub(super) atlas_verified: bool,
    // One visible board and the independent atlas fit can agree even when
    // none of its gates are in view. This evidence applies to that tile only.
    cropped_tile: Option<[i32; 2]>,
    pub(super) node_reference: Option<NodeReference>,
    previous_cursor: Option<(f32, f32)>,
    drag_display: Option<DragDisplay>,
    left_was_down: bool,
    pub(super) composited: bool,
    board_stamp: Option<[u8; 512]>,
    pub(super) settle_at: Option<Instant>,
    motion: TreeMotion,
    pub(super) pose: Option<MatchResult>,
    // TreeMotion uses an isotropic transform. Preserve the relative axis steps
    // from the last lattice fit so error does not grow across several boards.
    axis_ratio: f32,
    // Identity can be seen on a different frame from the two active gates.
    identities: HashSet<String>,
    pub(super) connections: HashMap<String, [ConnectionState; 4]>,
    next_scan: Option<Instant>,
}

impl ParagonTracking {
    pub(super) fn clear(&mut self) {
        self.unplaced = None;
        self.atlas = None;
        self.atlas_verified = false;
        self.cropped_tile = None;
        self.node_reference = None;
        self.previous_cursor = None;
        self.drag_display = None;
        self.left_was_down = false;
        self.board_stamp = None;
        self.settle_at = None;
        self.motion.reset();
        self.pose = None;
        self.identities.clear();
        self.connections.clear();
        self.next_scan = None;
    }

    #[cfg(test)]
    pub(super) fn view(
        &mut self,
        frame: &Frame<'_>,
        field: Field,
        build: &BuildData,
        variant: &BuildVariant,
        pointer: ((f32, f32), bool),
    ) -> ParagonView {
        self.view_with_background(frame, field, build, variant, pointer, None, None)
    }

    pub(super) fn view_with_background(
        &mut self,
        input: &impl crate::capture::FrameSource,
        field: Field,
        build: &BuildData,
        variant: &BuildVariant,
        pointer: ((f32, f32), bool),
        search: Option<&mut guide::ParagonSearch>,
        profile: Option<&Arc<crate::capture::panels::Projection>>,
    ) -> ParagonView {
        let now = Instant::now();
        let (cursor, down) = pointer;
        let just_pressed = down && !self.left_was_down;
        let mut view = self.measured_view(input, field, build, variant, pointer, search, profile);
        let frame = input.frame();
        self.left_was_down = down;
        view.full_board = field.full;
        let pitch_unit = frame.height as f32 * 0.03132;
        let Some(pose) = self.pose.filter(|p| {
            down && !view.marks.is_empty()
                && p.scale * pitch_unit >= frame.height as f32 * 0.054
                && self.node_reference.is_some()
        }) else {
            self.drag_display = None;
            return view;
        };
        let pitch = pose.scale * pitch_unit;
        let a = Alignment {
            x: pose.tx,
            y: pose.ty,
            step_x: pitch * self.axis_ratio,
            step_y: pitch * (2.0 - self.axis_ratio),
        };
        if self
            .drag_display
            .as_ref()
            .is_some_and(|d| (pitch / d.pitch - 1.0).abs() > 0.015)
        {
            self.drag_display = None;
        }
        self.drag_display.get_or_insert_with(|| {
            let mut drag = DragDisplay::new(&a, field, cursor, now);
            let col = ((cursor.0 - a.x) / a.step_x).round() as i32;
            let row = ((cursor.1 - a.y) / a.step_y).round() as i32;
            drag.blank_press = just_pressed
                && field.covers(cursor.0, cursor.1, frame)
                && self.atlas_verified
                && self
                    .atlas
                    .as_ref()
                    .is_some_and(|atlas| atlas.empty_tile(col, row));
            drag
        });
        self.refresh_display(&mut view, cursor, down, now);
        view
    }

    pub(super) fn refresh_display(
        &mut self,
        view: &mut ParagonView,
        pointer: (f32, f32),
        down: bool,
        now: Instant,
    ) -> bool {
        let Some(drag) = self.drag_display.as_mut() else {
            return false;
        };
        drag.composited = self.composited;
        let previous = view.display_offset;
        let correction = self.pose.filter(|_| down).and_then(|p| {
            let pitch = view.marks.first()?.pitch;
            let a = Alignment {
                x: p.tx,
                y: p.ty,
                step_x: pitch * self.axis_ratio,
                step_y: pitch * (2.0 - self.axis_ratio),
            };
            drag.correction(&a, pointer, now)
        });
        if correction.is_none() {
            self.drag_display = None;
        }
        view.display_offset = correction.unwrap_or_default();
        view.display_offset != previous
    }

    fn measured_view(
        &mut self,
        input: &impl crate::capture::FrameSource,
        field: Field,
        build: &BuildData,
        variant: &BuildVariant,
        pointer: ((f32, f32), bool),
        mut search: Option<&mut guide::ParagonSearch>,
        profile: Option<&Arc<crate::capture::panels::Projection>>,
    ) -> ParagonView {
        let frame = input.frame();
        let mut result = ParagonView {
            clip: field.clip,
            ..ParagonView::default()
        };
        if !build.paragon_catalog_complete || !variant.paragon_topology_complete {
            self.clear();
            return result;
        }
        let models = models_for(build);
        let Some(plans) = planned_boards(variant, &models).filter(|plans| !plans.is_empty()) else {
            self.clear();
            return result;
        };
        if let Some((a, reference)) = &self.unplaced {
            if reference.field == field && reference.agrees(frame) {
                let matches = match_visible_slots(frame, field, a, &models);
                if !matches.is_empty() {
                    result.record_matches(build, &plans, a, &matches, false);
                    return result;
                }
            }
            self.unplaced = None;
            self.next_scan = None;
        }
        if self.pose.is_some_and(|pose| pose.clip_rect != Some(field.clip)) {
            self.node_reference = None;
            // Opening or closing fullscreen changes the camera discontinuously.
            self.atlas_verified = false;
            self.cropped_tile = None;
            self.motion.reset();
            self.pose = None;
            self.next_scan = None;
        }
        let (cursor, dragging) = pointer;
        let unit = frame.height as f32 * 0.03132;
        let stamp = frame.board_stamp(field);
        let stamp_changed = self.board_stamp.replace(stamp).is_some_and(|old| {
            old.iter().zip(stamp).filter(|(a, b)| a.abs_diff(*b) > 14).count() >= 40
        });
        let prior_cursor = self.previous_cursor.replace(cursor).unwrap_or(cursor);
        let stationary = self.pose.is_some()
            && self
                .node_reference
                .as_ref()
                .is_some_and(|r| r.agrees(frame));
        let pan = if !stationary
            && dragging
            && self
                .pose
                .is_some_and(|p| p.scale * unit >= frame.height as f32 * 0.054)
        {
            self.node_reference.as_mut().and_then(|reference| {
                reference.follow_pan(
                    frame,
                    (cursor.0 - prior_cursor.0, cursor.1 - prior_cursor.1),
                )
            })
        } else {
            None
        };
        if let (Some(pose), Some((dx, dy))) = (&mut self.pose, pan) {
            pose.tx += dx as f32;
            pose.ty += dy as f32;
        }
        let image_locked = stationary || pan.is_some();
        let camera_changed = !image_locked && stamp_changed;
        let now = Instant::now();
        // In a magnified crop the rails and gates may all be offscreen. Fit
        // the new lattice phase to this frame and verify its absolute location
        // against the guide before publishing any marks from the previous pose.
        let fast_fit = self.pose.filter(|p| !image_locked && p.scale * unit >= frame.height as f32 * 0.054)
            .inspect(|_| crate::telemetry::count("paragon_fast_fit_attempt"))
            .and_then(|p| frame.grid_with_pitch(field, Some(p.scale * unit)))
            .and_then(|grid| {
                let origin = self.atlas.as_ref()?.origin(&grid)?;
                let matches = grid.point_matches(frame, field, &models, Some(origin), |x, y| grid.point(x, y));
                if !matches.iter().any(|m| plans.iter().any(|plan| same_board(m, plan)
                    && (m.x-origin.0,m.y-origin.1)==(plan.position[0]*SIDE as i32,plan.position[1]*SIDE as i32))) {
                    return None;
                }
                Some((refine_grid(frame, field, &grid, &matches), matches, Some(origin)))
            });
        if image_locked || fast_fit.is_some() { self.settle_at = None; }
        if camera_changed && self.pose.is_some() && fast_fit.is_none() {
            // Discard the old marks while the game animates to the new pose.
            // Solving an intermediate zoom frame can present it after the next
            // game frame is already on screen.
            self.settle_at = Some(now + Duration::from_millis(20));
        }
        if self.settle_at.is_some_and(|time| now < time) {
            return result;
        }
        let reacquire = self.settle_at.take().is_some() || camera_changed;
        let mut tracked = if image_locked { self.pose } else { None };
        if !image_locked && !reacquire {
            tracked = self.pose.and_then(|previous| {
                self.motion.track(frame.pixels, frame.width, frame.height, cursor, dragging, previous)
            });
        }
        let solved = search.as_mut().and_then(|search| search.take_grid(&models));
        let scan_due = reacquire || (!image_locked && self.next_scan.is_none_or(|time| now >= time));
        let fit = fast_fit.or(solved).or_else(|| {
            if !scan_due {
                return None;
            }
            self.next_scan = Some(now + Duration::from_millis(if tracked.is_some() { 200 } else { 55 }));
            let atlas = self.atlas.get_or_insert_with(|| Arc::new(Atlas::new(&plans, &models)));
            if let Some(search) = search {
                search.submit_grid(input, field, Some(atlas.clone()), profile);
                None
            } else {
                frame.projected_grid(field, profile.map(AsRef::as_ref)).and_then(|grid| locate_grid(frame, field, &models, &grid, Some(atlas)))
            }
        });
        if let Some((alignment, matches, origin)) = fit {
            self.next_scan = Some(now + Duration::from_millis(if tracked.is_some() { 200 } else { 55 }));
            let mut anchors = Vec::new();
            for m in &matches {
                let Some(plan) = plans.iter().find(|plan| same_board(m, plan)) else {
                    continue;
                };
                let states = observe_connections(frame, field, &alignment, m, plan, &plans, &matches, |_| false);
                if states.contains(&ConnectionState::Conflict) {
                    self.connections.remove(&plan.board.id);
                }
                let complete = connections_verified(&states);
                let verified = self.connections.get(&plan.board.id).is_some_and(connections_verified);
                // A visible, correctly oriented pair gives a fixed
                // position even when their other connections are out of view.
                let aligned = states.iter().any(|s| matches!(s, ConnectionState::Linked | ConnectionState::Aligned));
                let global = origin == Some((m.x - plan.position[0] * SIDE as i32,
                    m.y - plan.position[1] * SIDE as i32));
                if global || complete || aligned || verified || self.identities.contains(&plan.board.id)
                    || plan.board.incoming().next().is_none()
                {
                    let (x, y) = alignment.point(
                        m.x - plan.position[0] * SIDE as i32,
                        m.y - plan.position[1] * SIDE as i32,
                    );
                    if global && !states.contains(&ConnectionState::Conflict) {
                        anchors.insert(0, (x, y, true));
                    } else {
                        anchors.push((x, y, complete || aligned));
                    }
                }
            }
            if anchors.is_empty() && tracked.is_none() {
                // Anchor a local lattice only. Never seed guide coordinates from
                // the wrong board or an unconfirmed connection.
                if let Some(first) = matches.first() {
                    result.record_matches(build, &plans, &alignment, &matches, false);
                    let (x, y) = alignment.point(first.x, first.y);
                    let local = Alignment { x, y, ..alignment };
                    self.pose = None;
                    self.atlas_verified = false;
                    self.cropped_tile = None;
                    self.node_reference = None;
                    self.motion.reset();
                    self.unplaced = Some((local, NodeReference::at(frame, field, &alignment)));
                    return result;
                }
            }
            let pitch = alignment.pitch();
            let near = |&(x, y, _): &(f32, f32, bool)| {
                tracked.is_some_and(|p| {
                    (x - p.tx).hypot(y - p.ty) <= pitch * 0.75
                        && (pitch / (p.scale * unit) - 1.0).abs() < 0.04
                })
            };
            // Prefer a match agreeing with the moving camera. A new,
            // fully verified match can recover after a large jump.
            if let Some(&(tx, ty, _)) = anchors.iter().find(|candidate| near(candidate))
                .or_else(|| anchors.iter().find(|(_, _, complete)| *complete))
                .or_else(|| tracked.is_none().then(|| anchors.first()).flatten())
            {
                let pose = MatchResult {
                    tx,
                    ty,
                    scale: pitch / unit,
                    locked: true,
                    view: if field.full { ViewKind::Fullscreen } else { ViewKind::Panel },
                    clip_rect: Some(field.clip),
                    ..MatchResult::idle(0.0)
                };
                self.axis_ratio = alignment.step_x / pitch;
                self.pose = Some(pose);
                self.motion.seed(frame.pixels, frame.width, frame.height, cursor, pose);
                // Use the full scan's evidence before falling back to the
                // per-frame lattice whose samples straddle the same nodes.
                let observed = Alignment {
                    x: tx,
                    y: ty,
                    step_x: alignment.step_x,
                    step_y: alignment.step_y,
                };
                self.node_reference = Some(NodeReference::at(frame, field, &observed));
                let col = ((alignment.x - tx) / alignment.step_x).round() as i32;
                let row = ((alignment.y - ty) / alignment.step_y).round() as i32;
                let corroborated = matches.iter().filter(|m| {
                    plans.iter().any(|p| same_board(m, p) && p.position.map(|v| v * SIDE as i32)
                        == [m.x + col, m.y + row])
                }).collect::<Vec<_>>();
                let same_origin = origin == Some((-col, -row));
                self.cropped_tile = match matches.as_slice() {
                    [single] if same_origin && corroborated.len() == 1 => {
                        Some([single.x + col, single.y + row])
                    }
                    _ => None,
                };
                // A single identifiable board can retain a prior lock when
                // the same atlas origin is independently recovered in a crop.
                self.atlas_verified = same_origin
                    && (corroborated.len() >= 2 || corroborated.iter()
                        .any(|m| self.identities.contains(m.board.id)));
                let matches: Vec<_> = matches.into_iter().map(|m| Match {
                    x: m.x + col,
                    y: m.y + row,
                    ..m
                }).collect();
                self.draw(frame, field, build, &plans, &models, &observed, &matches, &mut result);
                return result;
            }
        }
        // A cropped board may lack enough unique cells for an absolute fit.
        // Keep its visual reference for this fallback, even after a large jump.
        if reacquire {
            tracked = self.pose.and_then(|previous| {
                self.motion.track(frame.pixels, frame.width, frame.height, cursor, dragging, previous)
            });
        }
        let Some(pose) = tracked else {
            return result;
        };
        if !image_locked {
            self.node_reference = None;
            self.atlas_verified = false;
            self.cropped_tile = None;
        }
        self.pose = Some(pose);
        let pitch = pose.scale * unit;
        let alignment = Alignment {
            x: pose.tx,
            y: pose.ty,
            step_x: pitch * self.axis_ratio,
            step_y: pitch * (2.0 - self.axis_ratio),
        };
        let matches = match_visible_slots(frame, field, &alignment, &models);
        self.draw(frame, field, build, &plans, &models, &alignment, &matches, &mut result);
        result
    }

    pub(super) fn draw(
        &mut self,
        frame: &Frame<'_>,
        field: Field,
        build: &BuildData,
        plans: &[PlannedBoard<'_>],
        models: &[Rotated<'_>],
        alignment: &Alignment,
        matches: &[Match<'_>],
        result: &mut ParagonView,
    ) {
        let anchored = self.atlas_verified || matches.iter().any(|m| plans.iter().any(|p|
            p.position.map(|i| i * SIDE as i32) == [m.x, m.y] && same_board(m, p)));
        result.record_matches(build, plans, alignment, matches, anchored);
        // Only remember a board identity at its expected world position.
        for m in matches {
            if let Some(plan) = plans.iter().find(|p| p.position.map(|i| i * SIDE as i32) == [m.x, m.y]) {
                if same_board(m, plan) {
                    // A local match must not promote itself into a verified
                    // atlas or establish a neighbour for another board.
                    if self.cropped_tile != Some([m.x, m.y]) || self.atlas_verified {
                        self.identities.insert(plan.board.id.clone());
                    }
                } else {
                    if self.cropped_tile == Some([m.x, m.y]) { self.cropped_tile = None; }
                    self.identities.remove(&plan.board.id);
                    self.connections.remove(&plan.board.id);
                }
            }
        }
        for plan in plans {
            let [x, y] = plan.position.map(|i| i * SIDE as i32);
            let (left, top) = alignment.point(x, y);
            let (right, bottom) = alignment.point(x + SIDE as i32 - 1, y + SIDE as i32 - 1);
            let clip = field.clip;
            if right < clip.x as f32 || bottom < clip.y as f32
                || left >= (clip.x + clip.w) as f32 || top >= (clip.y + clip.h) as f32
            {
                continue;
            }
            let sensed = matches.iter().find(|m| m.x == x && m.y == y);
            if sensed.is_some_and(|m| !same_board(m, plan)) {
                continue;
            }
            let cached = self.connections.get(&plan.board.id).copied();
            let board = sensed.map(|m| m.board).or_else(|| {
                cached.as_ref().filter(|states| connections_verified(states))?;
                models.iter().find(|m| m.id == plan.board.id && m.rotation == plan.board.rotation)
            });
            let Some(board) = board else { continue };
            let m = Match { x, y, board, score: 0.0 };
            let mut observed = observe_connections(frame, field, alignment, &m, plan, plans, matches, |index| {
                self.identities.contains(&plans[index].board.id)
            });
            // A positively identified wrong neighbour blocks that board only.
            // Keep the correctly located board but never offer this exit.
            if sensed.is_some() {
                for (side, state) in observed.iter_mut().enumerate() {
                    let Some(neighbor) = plan.neighbors[side] else { continue };
                    let expected = &plans[neighbor];
                    let [nx, ny] = expected.position.map(|i| i * SIDE as i32);
                    if *state == ConnectionState::Conflict && matches.iter().any(|other|
                        other.x == nx && other.y == ny && !same_board(other, expected)) {
                        *state = ConnectionState::Aligned;
                    }
                }
            }
            if observed.contains(&ConnectionState::Conflict) {
                // A cropped board can lose registration during a quick
                // movement. Hide it until the pose recovers, and discard its
                // earlier evidence once the board itself is located again.
                if sensed.is_some() {
                    self.connections.remove(&plan.board.id);
                }
                if self.cropped_tile == Some([x, y]) { self.cropped_tile = None; }
                continue;
            }
            let states = complete_connections(observed, cached);
            self.connections.insert(plan.board.id.clone(), states);
            let verified = connections_verified(&states) || (sensed.is_some()
                && (self.atlas_verified || observed.contains(&ConnectionState::Aligned)));
            // A close-up may show no gates at all. Project only this directly
            // identified board, with matching guide rotation and origin. Do
            // not infer a neighbour, a connection or a gate action.
            if !verified && sensed.is_some() && self.cropped_tile == Some([x, y])
                && observed.iter().all(|s| matches!(s, ConnectionState::Unknown | ConnectionState::Empty))
                && plan.board.incoming().next().is_some()
            {
                let before = result.marks.len();
                let pitch = alignment.pitch();
                super::draw_selected(frame, field, plan.board, &m, alignment, &mut result.marks,
                    super::Placement::Attached,
                    |x, y, kind| kind != super::MarkKind::Gate && frame.shows_rim(x, y, pitch, false, field),
                    |_, _, _, _| None);
                if result.marks.len() > before {
                    result.boards.push(build.paragon_boards[&plan.board.id].name.clone());
                }
                continue;
            }
            // The starting board can be identified even with its exit offscreen.
            if !verified && !(plan.board.incoming().next().is_none() && sensed.is_some()) {
                continue;
            }
            let before = result.marks.len();
            // Cached connections can keep the board registered while panning.
            // Only the current frame can say whether an exit is usable.
            draw_board(frame, field, build, plans, plan, &m, alignment, &observed, result);
            if verified || result.marks.len() > before {
                result.boards.push(build.paragon_boards[&plan.board.id].name.clone());
                if !verified {
                    result.instruction.get_or_insert_with(|| "起始盘已定位 · 移动视图确认相邻盘接门".into());
                }
            }
        }
    }
}
