//! Input can wake capture but cannot authorize work. Keep WGC polling, fault
//! invalidation and fresh frame accounting before any asynchronous replies.
use super::{surface::Invalidation, Active, Controls, Evidence, Frame, Live, Sample, Work};
use crate::{
    capture::{self, get_mouse_state, CaptureScene, CaptureStatus},
    character_class::ClassFrame,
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
        let now = Instant::now();
        if controls.visible
            && !surface.failed
            && self.input_wake.activity(now, previous_input.masks_mouse())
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
            let classes = &surface.observations.classes;
            let hero = classes.trusted();
            let eligible = controls.visible
                && !classes.suspended()
                && hero.is_none_or(|c| c.id() == self.guide.build.class_name);
            let variant = &self.guide.build.variants[layer.overlay.variant_idx];
            let prediction = match surface.observations.scenes.observed() {
                scene @ Scene::SkillTree(_)
                    if eligible
                        && matcher.is_some_and(|m| {
                            work.jobs
                                .skills
                                .wants_gpu(m, !work.page.current.locked, dragging, now)
                        }) =>
                {
                    scene
                }
                scene @ Scene::Paragon(_)
                    if eligible
                        && hero.is_some()
                        && !variant.paragon.is_empty()
                        && work.jobs.paragon.wants_gpu(now) =>
                {
                    scene
                }
                Scene::Warplan if eligible && work.page.warplan_anchor_search => Scene::Warplan,
                _ => Scene::Unknown,
            };
            let previous = surface.observations.scenes.observed();
            surface.capturer.request(capture::Request {
                snapshot: active.snapshot,
                slot: slot_request.is_some(),
                cards: eligible
                    && controls.has_affix_targets
                    && !previous.ends_character()
                    && !matches!(previous, Scene::Equipment | Scene::Talisman)
                    && work.jobs.cards.global_search_due(now),
                previous,
                panel: prediction,
                revision: self.guide.applied_revision,
                epoch: surface.epoch,
            }, matcher);
            self.grab(target)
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
            sampled,
            slot_request,
            status,
            grab_timing,
            dimensions_match,
        }
    }

    fn grab(
        &mut self,
        target: capture::WindowTarget,
    ) -> (CaptureStatus, Option<(Instant, Instant)>) {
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
        let status = surface.capturer.grab(&mut surface.pixels);
        if status.invalidates() && surface.observations.has_frame() {
            // A malformed surface cannot retain even a same-size overlay.
            // Revoke once before polling any work scheduled on the old one.
            surface.epoch += 1;
            work.invalidate(surface, layer, Invalidation::Fault(target));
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
            active: Active { target, .. },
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
        let previous_class = surface.observations.classes.trusted();
        let was_suspended = surface.observations.classes.suspended();
        let (new_frame, usable) = surface.observations.capture(status, dimensions_match);
        let scene_tracker = &mut surface.observations.scenes;
        let class_tracker = &mut surface.observations.classes;
        let frame = surface.pixels.view(target.width, target.height);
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
        if new_frame {
            surface.failed = false;
            let mut class_frame = ClassFrame::new(frame.pixels, frame.width, frame.height);
            if let Some(class) = &mut class_frame {
                class.gpu = Some(surface.capturer.evidence());
            }
            let observed = {
                let _page = telemetry::span("page_probe");
                surface.capturer.reduced_scene().unwrap_or_else(|| {
                    class_frame.map_or(Scene::Unknown, |class| scene::classify(&frame, class))
                })
            };
            input_changed = if surface.capturer.reduced_scene().is_some() {
                scene_tracker.observe_exit(observed, surface.capturer.evidence())
            } else {
                scene_tracker.observe_frame(observed, class_frame)
            };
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
        if usable && (!scene_tracker.awaiting_game() || scene_tracker.observed().ends_character()) {
            class_tracker.observe(&frame, scene_tracker, new_frame, controls.visible, now);
        }
        if !usable {
            surface.hero.clear();
        } else if new_frame && self.guide.desktop.is_some() {
            surface.hero.observe_capture(
                &work.readers.ocr,
                &frame,
                scene_tracker.observed(),
                now,
                surface.capturer.hero_details(),
            );
        }
        let game_class = class_tracker.trusted();
        let class_confirmed =
            game_class.is_some_and(|class| class.id() == self.guide.build.class_name);
        let wrong_class = game_class.is_some() && !class_confirmed;
        let blocked = wrong_class || class_tracker.suspended();
        let class_changed =
            game_class != previous_class || was_suspended != class_tracker.suspended();
        Evidence {
            new_frame,
            usable,
            previous_bar,
            pointer: (x, y),
            pressed,
            button_changed,
            game_class,
            class_confirmed,
            wrong_class,
            blocked,
            class_changed,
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
                class_delay: self.classes.confirmation_delay(now),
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
