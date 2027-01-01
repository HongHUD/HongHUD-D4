//! Input can wake capture but cannot authorize work. Keep WGC polling, fault
//! invalidation and fresh frame accounting before any asynchronous replies.
use super::{surface::Invalidation, Active, Controls, Evidence, Frame, Live, Sample, Work};
use crate::{
    capture::{self, get_mouse_state, CaptureScene, CaptureStatus},
    runtime::{schedule, WorkMode},
    scene::{self, Scene},
    telemetry::{self, Level},
};
use std::{thread, time::Instant};

impl Live {
    pub(super) fn sample(&mut self, mut active: Active, controls: &Controls) -> Sample {
        let target = active.target;
        let surface = &mut self.surface;
        let layer = &mut self.layer;
        let work = &mut self.work;
        surface.capturer.attach_window(target);

        let pointer = get_mouse_state();
        let local = pointer.map(|(x, y, _)| target.local_pointer(x, y));
        let mouse = local.unwrap_or((-1, -1));
        let mouse_down = pointer.is_some_and(|(_, _, down)| down);
        let previous_input = surface.observations.scenes.input;
        let (x, y) = previous_input.pointer(mouse);
        let pressed = mouse_down && !previous_input.masks_mouse();
        let button_changed = pressed != work.page.drag_settle.pressed;
        if work.page.mode == WorkMode::Warplan && button_changed && pressed {
            if let Some(trace) = &mut work.jobs.warplan_trace {
                trace.press();
            }
            if let Some(view) = work
                .page
                .warplan_view
                .as_ref()
                .filter(|v| v.leaving(x, y, target.width, target.height))
            {
                surface
                    .observations
                    .warplan
                    .leave(view.branch.clone(), Instant::now());
                work.page.warplan_view = None;
                layer.need_redraw = true;
                if let Some(trace) = &mut work.jobs.warplan_trace {
                    trace.hide();
                }
            }
        }
        let moved_during_drag = (pressed || work.page.drag_settle.pressed)
            && (button_changed || work.page.drag_settle.cursor != Some((x, y)));
        let keyboard_compare = (controls.visible
            && !surface.failed
            && controls.has_affix_targets
            && work.page.mode == WorkMode::Equipment
            && !previous_input.masks_mouse())
            .then(capture::InputWake::alt_held);
        let now = Instant::now();
        if controls.visible
            && !surface.failed
            && self.input_wake.activity(now, previous_input.masks_mouse(), keyboard_compare)
        {
            work.pace
                .input_activity(now, work.page.mode.capture_scene());
            telemetry::count("capture_input_wake");
        }
        if work.page.mode == WorkMode::Warplan && work.page.drag_settle.cursor != Some((x, y)) {
            work.pace.expedite_confirmation(now);
        }
        if work.page.mode == WorkMode::Idle
            && (moved_during_drag || layer.overlay.map_wheel)
            && layer.overlay.hellwyrm.drag()
        {
            if layer.overlay.map_wheel {
                telemetry::count("hellwyrm_zoom_wake");
            }
            if button_changed || layer.overlay.map_wheel {
                work.pace.wake();
            } else {
                work.pace.expedite_confirmation(now);
            }
        }
        work.page.drag_settle.update((x, y), pressed, now);
        if !previous_input.masks_mouse()
            && matches!(work.page.mode, WorkMode::Equipment | WorkMode::Talisman)
        {
            if button_changed
                || work
                    .page
                    .equipment_pointer
                    .is_none_or(|(px, py)| x.abs_diff(px).max(y.abs_diff(py)) > 5)
            {
                work.page.equipment_pointer = Some((x, y));
                if (work.page.mode == WorkMode::Equipment && controls.has_affix_targets)
                    || work.page.panels.talisman.is_some()
                {
                    work.pace.equipment_hover(now);
                } else {
                    work.pace.activity(now, CaptureScene::Equipment);
                }
            }
        } else if moved_during_drag {
            work.pace.activity(now, work.page.mode.capture_scene());
            if work.page.mode == WorkMode::SkillCandidate {
                work.jobs.skills.reset();
            }
        }
        let sampled = active.snapshot || work.pace.ready(now);
        // Claim the next scheduled capture, including a new input wake.
        active.snapshot |= sampled && surface.snapshot_wait.is_some();
        let slot_request = (sampled
            && controls.visible
            && work.page.mode == WorkMode::Equipment
            && layer.overlay.affix_details)
            .then(|| work.jobs.cards.slot_request(previous_input, target.height))
            .flatten();
        if !controls.visible
            || !matches!(work.page.mode, WorkMode::SkillCandidate | WorkMode::Paragon)
        {
            surface.pixels.release_spare();
        }
        let (status, grab_timing) = if sampled {
            // A first observation can prepare the confirming frame. It never
            // authorizes a reader, and an incorrect prediction falls back to CPU.
            let matcher = work.jobs.matcher.as_ref();
            let dragging = pressed || work.page.drag_settle.check_at.is_some();
            let variant = &self.guide.build.variants[layer.overlay.variant_idx];
            let prediction = match surface.observations.scenes.observed() {
                scene @ Scene::SkillTree(_)
                    if controls.visible
                        && work.plans.skill_tree
                        && matcher.is_some_and(|m| {
                            work.jobs
                                .skills
                                .wants_gpu(m, !work.page.current.locked, dragging, now)
                        }) =>
                {
                    scene
                }
                scene @ Scene::Paragon(_)
                    if controls.visible
                        && !variant.paragon.is_empty()
                        && work.jobs.paragon.wants_gpu(now) =>
                {
                    scene
                }
                Scene::Warplan if controls.visible && work.page.warplan_anchor_search => Scene::Warplan,
                _ => Scene::Unknown,
            };
            let previous = surface.observations.scenes.observed();
            surface.capturer.request(capture::Request {
                snapshot: active.snapshot,
                slot: slot_request.is_some(),
                cards: controls.visible
                    && controls.has_affix_targets
                    && !previous.ends_character()
                    && !matches!(previous, Scene::Equipment | Scene::Talisman)
                    && work.jobs.cards.global_search_due(now),
                previous,
                panel: prediction,
                revision: self.guide.applied_revision,
                epoch: surface.epoch,
            }, matcher);
            self.grab()
        } else {
            let status = if surface.failed {
                CaptureStatus::Error
            } else {
                CaptureStatus::Unchanged
            };
            (status, None)
        };
        let dimensions_match = (target.width, target.height)
            == (self.surface.capturer.width, self.surface.capturer.height);
        if active.snapshot && status == CaptureStatus::Unchanged
            && self.surface.capturer.reduced_scene().is_some()
        {
            self.surface.snapshot_wait.get_or_insert((
                now + std::time::Duration::from_millis(500), controls.settings.snapshot_key,
            ));
            active.snapshot = false;
        } else if active.snapshot || status.invalidates() {
            self.surface.snapshot_wait = None;
        }
        Sample {
            active,
            now,
            local,
            mouse_down,
            button_changed,
            previous_input,
            keyboard_compare,
            gamepad_compare: self.input_wake.compare_held(),
            sampled,
            slot_request,
            status,
            grab_timing,
            dimensions_match,
        }
    }

    fn grab(&mut self) -> (CaptureStatus, Option<(Instant, Instant)>) {
        let surface = &mut self.surface;
        let layer = &mut self.layer;
        let work = &mut self.work;
        let grab_start =
            (work.affix_trace.is_some() || work.jobs.warplan_trace.is_some()).then(Instant::now);
        let _grab = telemetry::span(if work.page.mode == WorkMode::Idle {
            "capture_grab_idle"
        } else {
            "capture_grab_active"
        });
        let measurement = crate::quality::begin_grab();
        let status = surface.capturer.grab(&mut surface.pixels);
        if let Some(m) = measurement { m.captured(status); }
        if status.invalidates() && surface.observations.has_frame() {
            // A malformed surface cannot retain even a same-size overlay.
            // Revoke once before polling any work scheduled on the old one.
            surface.epoch += 1;
            work.invalidate(surface, layer, Invalidation::Fault);
        }
        if status == CaptureStatus::Error && !surface.failed {
            telemetry::event(
                Level::Warn,
                "capture_failed",
                format_args!("{} capture failed", surface.capturer.backend()),
            );
        }
        surface.failed |= status == CaptureStatus::Error;
        telemetry::count(match status {
            CaptureStatus::NewFrame => "capture_new",
            CaptureStatus::Unchanged => "capture_empty",
            CaptureStatus::InvalidFrame => "capture_invalid",
            CaptureStatus::Error => "capture_error",
        });
        (status, grab_start.map(|start| (start, Instant::now())))
    }

    pub(super) fn observe(&mut self, sample: &Sample, controls: &Controls) -> Evidence {
        let Sample {
            now,
            local,
            mouse_down,
            button_changed,
            previous_input,
            status,
            dimensions_match,
            ..
        } = *sample;
        let mouse = local.unwrap_or((-1, -1));
        let surface = &mut self.surface;
        let layer = &mut self.layer;
        let work = &mut self.work;
        let input = surface.capturer.input(&surface.pixels);
        let dimensions_match = dimensions_match && input.is_some();
        let (new_frame, usable) = surface.observations.capture(status, dimensions_match);
        let scene_tracker = &mut surface.observations.scenes;
        let payload = input.as_ref().filter(|_| usable);
        let mut input_changed = false;
        let previous_bar = scene_tracker.gpu.and_then(|g| g.bar_pose);
        if !controls.visible {
            telemetry::count(if self.guide.error.is_some() {
                "foreground_selection_error_tick"
            } else if !layer.overlay.visibility.requested() {
                "foreground_hidden_tick"
            } else {
                "foreground_no_targets_tick"
            });
        } else if !new_frame && usable && work.page.mode == WorkMode::Idle {
            telemetry::count("idle_cached_tick");
        }
        if let Some(payload) = payload.filter(|_| new_frame) {
            surface.failed = false;
            let (observed, revoked) = {
                let _page = telemetry::span("page_probe");
                scene_tracker.observe_input(payload, surface.capturer.evidence(), work.plans.mechanic_tab())
            };
            input_changed = revoked;
            surface.observations.warplan.observe(observed, now);
        }
        let input = scene_tracker.input;
        let (x, y) = input.pointer(mouse);

        let pressed = mouse_down && !input.masks_mouse();
        let button_changed =
            !input.masks_mouse() && (button_changed || pressed != work.page.drag_settle.pressed);
        if input_changed {
            use scene::PanelInput::Outside;
            work.page.input_changed(
                &mut work.jobs,
                &mut work.pace,
                now,
                input != Outside && previous_input != Outside,
            );
            layer.overlay.affix_details = false;
            work.end_hover();
            layer.need_redraw = true;
        }
        Evidence {
            new_frame,
            usable,
            previous_bar,
            pointer: (x, y),
            pressed,
            button_changed,
        }
    }
}

impl Frame<'_> {
    pub(super) fn wait(&self, work: &mut Work, layer: &super::Layer, cards: &super::Cards) {
        let Sample {
            sampled,
            now,
            status,
            ..
        } = *self.sample;
        let Evidence {
            usable,
            pressed,
            new_frame,
            ..
        } = *self.evidence;
        let page = &work.page;
        if sampled {
            let hints = schedule::CaptureHints {
                card_due: cards.due,
                map_interval: if page.mode == WorkMode::Idle
                    && usable
                    && layer.overlay.visibility.enabled()
                {
                    layer.overlay.hellwyrm.capture_interval(pressed)
                } else {
                    None
                },
                confirm_scene: new_frame && self.scenes.needs_confirmation(),
            };
            hints.apply(&mut work.pace, now, status, page.mode);
        }
        let wait = schedule::wait(
            page.mode,
            status,
            page.mode == WorkMode::Idle && layer.overlay.hellwyrm.fast_poll(),
            page.current.locked || page.paragon_view.is_some(),
        );
        if cards.equipment_or_global() {
            work.jobs.cards.wait_for_reply(wait);
        } else {
            thread::sleep(wait);
        }
    }
}
