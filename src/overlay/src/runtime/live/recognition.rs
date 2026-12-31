//! The same frame decision gates every reader. Preserve ordering: first
//! revoke superseded jobs, then poll the page, the one card task and skills.
use super::{Cards, Controls, Evidence, Frame, Guide, Layer, Work};
use crate::{
    capture::{CapturePace, CaptureScene},
    icon_rim, markers_moved,
    matcher::{MatchResult, SkillTreeMatcher},
    runtime::{
        self,
        schedule::{BranchChange, MapTask},
        Page, WorkMode,
    },
    scene::Scene,
    skill_progress,
    skill_search::SkillSearch,
    telemetry, update_skill_candidate,
};
use std::time::{Duration, Instant};

impl Frame<'_> {
    pub(super) fn update_context(
        &self,
        controls: &Controls,
        guide: &Guide,
        work: &mut Work,
        layer: &mut Layer,
        mismatch_since: &mut Option<Instant>,
    ) {
        let target = self.sample.active.target;
        let now = self.sample.now;
        let Evidence {
            new_frame,
            usable,
            blocked,
            wrong_class,
            ..
        } = *self.evidence;
        // WGC may deliver no more pixels while the map stays stationary.
        // Recheck once when a same-window guide reset cleared the worker.
        let map_task = self.access.map_task(
            layer.overlay.hellwyrm.enabled(),
            new_frame,
            controls.recheck_map,
        );
        layer.need_redraw |= match map_task {
            MapTask::Clear => layer.overlay.hellwyrm.clear(),
            MapTask::Observe(scene) => {
                let _maps = telemetry::span("hellwyrm_map");
                let frame = self.pixels.view(target.width, target.height);
                layer.overlay.hellwyrm.observe(&frame, scene, now)
            }
            MapTask::Poll => layer.overlay.hellwyrm.poll(
                &self.pixels.view(target.width, target.height), now,
            ),
        };
        let notice = guide
            .boss_notice
            .filter(|_| self.access.show_boss(controls.settings.boss_gameplay_only));
        if notice != layer.overlay.boss_notice {
            layer.overlay.boss_notice = notice;
            layer.need_redraw = true;
        }
        if !blocked {
            *mismatch_since = None;
        }
        let mismatch = wrong_class
            && controls.visible
            && usable
            && now.saturating_duration_since(*mismatch_since.get_or_insert(now))
                < Duration::from_secs(4);
        if mismatch != layer.overlay.mismatch_notice {
            layer.overlay.mismatch_notice = mismatch;
            layer.need_redraw = true;
        }
        if self.evidence.class_changed {
            work.jobs.skills.reset();
            layer.need_redraw = true;
        }
        if blocked && work.page.current.locked {
            if let Some(matcher) = &mut work.jobs.matcher {
                matcher.reset();
            }
            work.page.current = MatchResult::idle(0.0);
        }
    }

    pub(super) fn update_page(
        &self,
        guide: &Guide,
        work: &mut Work,
        layer: &mut Layer,
        branch: &mut BranchChange,
    ) -> bool {
        let target = self.sample.active.target;
        let now = self.sample.now;
        let frame = self.pixels.view(target.width, target.height);
        let Evidence {
            new_frame,
            usable,
            button_changed,
            pressed,
            ..
        } = *self.evidence;
        let cursor = self.evidence.cursor();
        let variant = &guide.build.variants[layer.overlay.variant_idx];
        let mut paragon_redraw = false;
        work.jobs.paragon.poll_background();
        if new_frame
            || layer.need_redraw
            || !usable
            || (work.page.mode == WorkMode::Paragon
                && (button_changed || work.jobs.paragon.needs_update()))
            || work.page.drag_settle.ready(Instant::now())
        {
            let scene = self.access.page();
            if work.jobs.matcher.as_mut().is_some_and(|m| {
                update_skill_candidate(
                    m,
                    &mut work.page.current,
                    scene,
                    self.evidence.class_confirmed,
                )
            }) {
                work.jobs.skills.reset();
                layer.need_redraw = true;
            }
            let next_mode = self
                .access
                .next_mode(work.page.mode, || work.jobs.paragon.fading(cursor));
            if work.page.mode != next_mode {
                work.page.reset(
                    runtime::Boundary::Mode(next_mode, now),
                    &mut work.jobs,
                    &mut layer.overlay,
                    &mut work.pace,
                );
                layer.need_redraw = true;
            }
            if let Scene::SkillTree(view) = scene {
                let drawer = skill_progress::drawer::bounds(
                    &icon_rim::RimFrame {
                        pixels: frame.pixels,
                        width: frame.width,
                        height: frame.height,
                    },
                    view,
                );
                if work.page.skill_drawer != drawer {
                    // Do not draw a solved frame captured before the drawer moved.
                    work.jobs.skills.reset();
                    work.page.skill_drawer = drawer;
                    layer.need_redraw = true;
                }
            }
            let had_wheel = work.page.panels.talisman.is_some();
            let probes = new_frame.then(|| self.capturer.panel_evidence()).flatten();
            let panel = work.page.read_panel_with_gpu(
                &frame,
                &guide.build,
                layer.overlay.variant_idx,
                &work.plans,
                self.evidence.game_class,
                scene,
                self.scenes.gpu,
                branch,
                probes,
            );
            if had_wheel && work.page.panels.talisman.is_none() {
                work.jobs.cards.clear();
            }
            layer.need_redraw |= panel.redraw;
            if panel.activity {
                work.pace.activity(now, work.page.mode.capture_scene());
            }
            if work.page.mode == WorkMode::Paragon {
                work.jobs
                    .paragon
                    .set_composited(layer.overlay.composited_board());
                let next = match scene {
                    Scene::Paragon(field) => {
                        let _probe = telemetry::span("paragon_probe");
                        Some(work.jobs.paragon.update_with_gpu(
                            &frame,
                            field,
                            &guide.build,
                            variant,
                            self.evidence.class_confirmed,
                            cursor,
                            pressed,
                            probes,
                        ))
                    }
                    _ => {
                        work.jobs.paragon.invalidate_background();
                        None
                    }
                };
                paragon_redraw = next != work.page.paragon_view;
                work.page.paragon_view = next;
                if new_frame && paragon_redraw {
                    work.pace.activity(now, CaptureScene::Tree);
                }
            }
        }
        paragon_redraw
    }

    pub(super) fn without_client(&self, work: &mut Work, layer: &mut Layer) -> Cards {
        debug_assert!(!self.access.show);
        if work.page.mode != WorkMode::Idle {
            work.page.reset(
                runtime::Boundary::Session, &mut work.jobs, &mut layer.overlay, &mut work.pace,
            );
            work.readers.crafting.clear();
            work.readers.investment.clear();
            work.readers.options.clear();
        }
        // An idle HUD may still own a global card when the client is lost.
        work.jobs.cards.clear();
        work.jobs.cards.retire_cancelled();
        self.observe_report(work, layer, "skip");
        Cards { task: "skip", equipment: false, global: false, panel: false, changed: false, due: false }
    }

    fn observe_report(&self, work: &Work, layer: &mut Layer, task: &'static str) {
        if self.evidence.new_frame {
            layer.reports.observe(
                self.scenes,
                self.classes.status(),
                self.sample.now,
                self.access,
                work.page.mode,
                task,
                self.capturer.source_time_100ns(),
                Some(self.capturer.receipt(self.scenes.observed(), self.scenes.input)),
            );
        }
    }

    pub(super) fn read_cards(&self, guide: &Guide, work: &mut Work, layer: &mut Layer) -> Cards {
        let target = self.sample.active.target;
        let now = self.sample.now;
        let frame = self.pixels.view(target.width, target.height);
        let new_frame = self.evidence.new_frame;
        let cursor = self.evidence.cursor();
        let (x, y) = self.evidence.pointer;
        let mouse = self.sample.local.unwrap_or((-1, -1));
        let input = self.scenes.input;
        let variant = &guide.build.variants[layer.overlay.variant_idx];
        let card_task = runtime::schedule::CardTask::route(
            self.access,
            &variant.gear_affixes,
            work.plans
                .talisman
                .as_ref()
                .filter(|_| work.page.panels.talisman.is_some()),
            &frame,
            mouse,
        );
        let global = matches!(card_task, runtime::schedule::CardTask::Global(_));
        let task_name = card_task.name();
        #[cfg(feature = "ocr-gpu")]
        if new_frame && global && self.access.page() == Scene::GameplayHud {
            // Only an authorized, foreground HUD with actual gear targets
            // can start the optional reader before the inventory opens.
            work.jobs.cards.prepare_reader();
        }
        self.observe_report(work, layer, task_name);
        let scanning_affixes = matches!(card_task, runtime::schedule::CardTask::Equipment(..));
        let scanning_cards = !matches!(card_task, runtime::schedule::CardTask::Skip);
        let had_affix =
            work.affix_trace.is_some() && work.jobs.cards.views().iter().any(Option::is_some);
        let trace_hover = work.affix_trace.as_mut().and_then(|trace| {
            trace.observe_pointer(
                cursor,
                (target.width, target.height),
                scanning_cards && !input.masks_mouse(),
                now,
            )
        });
        let card_update = card_task.run(
            &mut work.jobs.cards,
            self.scenes.gpu,
            &frame,
            (x, y),
            new_frame,
            trace_hover,
            &mut work.pace,
            now,
        );
        if scanning_affixes || global {
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
            let alternate =
                !input.masks_mouse() && unsafe { GetAsyncKeyState(VK_MENU.0.into()) < 0 };
            let (changed, _) = work.jobs.cards.select_live_slot(
                variant,
                &guide.build.class_name,
                &frame,
                input,
                alternate,
            );
            layer.need_redraw |= changed;
        }
        if scanning_affixes && new_frame {
            if let Some(request) = self.sample.slot_request {
                layer.need_redraw |= work.jobs.cards.accept_slot(
                    request,
                    input,
                    self.capturer.observed_slot(),
                    &frame,
                );
            }
        }
        if card_update.recovered {
            if let (Some(trace), Some(hover)) = (&mut work.affix_trace, trace_hover) {
                trace.write(serde_json::json!({
                    "event":"hover_recovered",
                    "ms":now.saturating_duration_since(hover).as_secs_f64() * 1000.0
                }));
            }
        }
        if let Some(trace) = work.affix_trace.as_mut() {
            trace.capture(
                self.pixels,
                (target.width, target.height),
                cursor,
                self.sample.grab_timing.filter(|_| new_frame),
                new_frame
                    .then(|| self.capturer.trace_source_time())
                    .flatten(),
                work.jobs.cards.take_frame_timing(),
            );
            if had_affix && work.jobs.cards.views().iter().all(Option::is_none) {
                trace.write(serde_json::json!({"event":"hidden"}));
            }
            let scans = work.jobs.cards.scans_started();
            if work.traced_scans != scans {
                work.traced_scans = scans;
                trace.dispatch(scans, Instant::now());
            }
            while let Some(completion) = work.jobs.cards.take_scan_trace() {
                trace.completion(completion);
            }
        }
        Cards {
            task: task_name,
            equipment: scanning_affixes,
            global,
            panel: scanning_cards && !global,
            changed: card_update.changed,
            due: card_update.card_due,
        }
    }

    pub(super) fn track_skills(
        &self,
        page: &mut Page,
        matcher: &mut Option<SkillTreeMatcher>,
        skills: &mut SkillSearch,
        pace: &mut CapturePace,
        layer: &mut Layer,
        capture_failed: bool,
    ) {
        let target = self.sample.active.target;
        let now = self.sample.now;
        let dimensions_match = self.sample.dimensions_match;
        let frame = self.pixels.view(target.width, target.height);
        let Evidence {
            new_frame,
            usable,
            pressed,
            ..
        } = *self.evidence;
        let cursor = self.evidence.cursor();
        let live_bar = self.scenes.gpu.and_then(|g| g.bar_pose);
        if let Some(matcher) = matcher
            .as_mut()
            .filter(|_| usable && page.mode == WorkMode::SkillCandidate)
        {
            if new_frame {
                skills.observe(
                    self.pixels,
                    target.width,
                    matcher.view_clip(target.width, target.height),
                );
            }
            // A background match establishes a reference, not permission to
            // paint old pixels. Revalidate it against the current client even
            // on an empty poll if a newer capture arrived during the search.
            let reply = skills.poll(matcher, Instant::now());
            let rechecking = reply.is_some();
            let track_current = match reply {
                Some((matched, image)) if image.is_current(&frame, live_bar) => {
                    skills.recovered_tracking();
                    page.current = matched;
                    false
                }
                Some(_) => true,
                None => new_frame && matcher.has_reference(),
            };
            if track_current {
                let _track = telemetry::span("skill_track");
                let tracked = matcher.track_bgra(
                    self.pixels,
                    target.width,
                    target.height,
                    cursor,
                    pressed || page.was_dragging || page.drag_settle.check_at.is_some(),
                );
                if let Some(matched) = tracked {
                    if markers_moved(page.current, matched, target.width, target.height) {
                        pace.activity(now, CaptureScene::Tree);
                    }
                    if rechecking || !page.current.locked {
                        skills.recovered_tracking();
                    }
                    page.current = matched;
                } else {
                    if rechecking {
                        skills.rejected_reference(Instant::now());
                    }
                    if page.current.locked {
                        page.current = MatchResult::idle(0.0);
                        layer.need_redraw = true;
                    }
                }
            }
            if new_frame {
                page.was_dragging = pressed;
            }
            // Capture can stop producing frames once the canvas is still.
            if page.drag_settle.ready(Instant::now()) {
                page.drag_settle.check_at = None;
                if page.current.locked {
                    skills.request_reanchor();
                }
            }
            let following_drag = pressed || page.drag_settle.check_at.is_some();
            skills.submit_frame_with_gpu(
                matcher,
                &frame,
                live_bar,
                cursor,
                following_drag,
                !page.current.locked,
                Instant::now(),
                new_frame.then(|| self.capturer.panel_evidence()).flatten(),
            );
        } else {
            if !dimensions_match || capture_failed {
                if let Some(matcher) = matcher {
                    matcher.reset();
                }
                skills.reset();
                page.current = MatchResult::idle(0.0);
            }
            page.drag_settle.check_at = None;
        }
    }
}
