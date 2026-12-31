//! Only a successful submission updates the retained layer. A target change
//! cancels the whole tick, whereas a backend error retries with backoff.
use super::{publication::Draw, Frame, Layer};
use crate::{
    affix_trace::AffixTrace,
    capture::{self, CapturePace, GameWindows},
    markers_moved,
    runtime::{self, WorkMode},
    telemetry, warplan_trace, working_set_mb, Presentation,
};
use std::{
    thread,
    time::{Duration, Instant},
};

impl Layer {
    pub(super) fn poll_reports(&mut self, now: Instant, show: bool) {
        let message = self.reports.poll(now, show && self.presentation.retry_at.is_none(), |text| {
            self.overlay.report_in_tray(text);
        });
        if self.overlay.report_notice != message {
            self.overlay.report_notice = message;
            self.need_redraw = true;
        }
    }

    fn dirty(&self, frame: &Frame<'_>, draw: &Draw<'_>) -> bool {
        let target = frame.sample.active.target;
        let publication = draw.publication;
        let (show, guidance) = (publication.show, publication.guidance);
        let runtime::Display {
            pose: display,
            feedback,
            ..
        } = publication.content;
        let changed = self.presented.is_none_or(|(pos, previous, had_guidance)| {
            pos != target
                || had_guidance != guidance
                || markers_moved(previous, display, target.width, target.height)
        });
        // Assignment uses panel.redraw for its measured slot bounds. Only
        // the locked tree samples the action bar while rendering.
        let bar = feedback.bar_pose.map(capture::BarPose::sampling_key);
        let dirty = show
            && (self.need_redraw
                || self.presented_feedback.bounds != feedback.bounds
                || changed
                || draw.refresh
                || (display.locked
                    && self
                        .presented_feedback
                        .bar_pose
                        .map(capture::BarPose::sampling_key)
                        != bar)
                || self.presented_feedback.investment != feedback.investment
                || self.presented_feedback.artisan != feedback.artisan
                || self.presented_feedback.mechanic_marks != feedback.mechanic_marks
                || self.presented_feedback.enchant_slots != feedback.enchant_slots
                || self.presented_feedback.cards != feedback.cards
                || self.presented_feedback.issue != feedback.issue
                || (self.overlay.affix_details
                    && (
                        self.presented_feedback.body_edges,
                        self.presented_feedback.opens_right,
                    ) != (feedback.body_edges, feedback.opens_right))
                || (self.overlay.affix_details
                    && self
                        .overlay
                        .detail_panel
                        .is_some_and(|p| feedback.overlaps(p))));
        // Compare adjacent observations, not the last draw: a skipped change
        // must not be counted again on every poll or on an unchanged bar.
        if frame.evidence.new_frame
            && show
            && !dirty
            && !display.locked
            && frame
                .evidence
                .previous_bar
                .map(capture::BarPose::sampling_key)
                != bar
        {
            telemetry::count("render_bar_change_no_draw");
        }
        dirty
    }

    /// None means the foreground changed during drawing. Do not send any
    /// desktop state or F7 snapshot for such an abandoned tick.
    pub(super) fn present(
        &mut self,
        frame: &Frame<'_>,
        draw: &Draw<'_>,
        windows: &mut GameWindows,
        warplan_trace: &mut Option<warplan_trace::Trace>,
        affix_trace: &mut Option<AffixTrace>,
        capture_pace: &mut CapturePace,
    ) -> Option<bool> {
        let target = frame.sample.active.target;
        let now = frame.sample.now;
        let publication = draw.publication;
        let draw_start = draw.draw_start;
        // Badge, bezel, pointer and tooltip all refer to this client image.
        let overlay_frame = (frame.evidence.usable && frame.capturer.reduced_scene().is_none())
            .then_some(&frame.pixels[..]);
        self.poll_reports(now, publication.show);
        let (show, guidance) = (publication.show, publication.guidance);
        let runtime::Display {
            pose: display,
            affixes: affix_views,
            feedback,
            ..
        } = publication.content;
        self.need_redraw |= self
            .overlay
            .sync_affix_details(draw.cards.equipment_or_global() && affix_views[0].is_some());
        self.need_redraw |= self.overlay.update_target_card(
            draw.guide.desktop_dir.as_deref(),
            draw.guide.revision,
            affix_views[0],
        );
        let testing =
            self.card_bench.is_some() && self.overlay.affix_details && affix_views[0].is_some();
        let bench_due = self
            .card_bench
            .as_mut()
            .is_some_and(|b| b.due(testing && self.overlay.card_ready()));
        self.need_redraw |= bench_due || self.overlay.composition_retry_due();
        let dirty = self.dirty(frame, draw);
        if !show {
            self.overlay.set_window_active(false);
            if let Some(trace) = warplan_trace {
                trace.hide();
            }
            self.presentation = Presentation::default();
            self.presented = None;
            self.need_redraw = false;
        }
        if dirty && self.presentation.ready(Instant::now()) {
            let _render = telemetry::span("render");
            let bench_started = testing.then(Instant::now);
            let submitted = self.overlay.render_if(
                &draw.guide.build,
                target,
                overlay_frame,
                &publication.content,
                frame.evidence.game_class,
                || self.presentation.authorize(target, windows.foreground()),
            );
            if std::mem::take(&mut self.presentation.cancelled) {
                // A target change is not a graphics failure. Never publish
                // feedback or a successful timing for this rejected frame.
                self.overlay.set_window_active(false);
                if let Some(trace) = warplan_trace {
                    trace.hide();
                }
                self.presented = None;
                self.need_redraw = true;
                if frame.sample.active.snapshot {
                    self.reports.notify("游戏窗口已变化，请重新截图");
                }
                // The normal loop footer is skipped. A drag must not turn
                // rejected submissions into a busy loop of WGC readbacks.
                if frame.sample.sampled {
                    capture_pace.sampled(now, frame.sample.status, draw.page.mode.capture_scene());
                }
                thread::sleep(runtime::schedule::wait(
                    WorkMode::Idle,
                    frame.sample.status,
                    false,
                    false,
                ));
                return None;
            }
            if let (Some(bench), Some(start)) = (&mut self.card_bench, bench_started) {
                let elapsed = start.elapsed();
                bench.record(
                    elapsed,
                    bench_due,
                    submitted,
                    &self.overlay,
                    feedback,
                    affix_views[1].is_some(),
                );
            }
            self.presentation.record(submitted, Instant::now());
            if submitted {
                // A successful Present/UpdateLayeredWindow is observable.
                // It does not establish scan-out time or a visible match.
                if let Some((name, start)) = self.first_submit.take() {
                    telemetry::elapsed(name, Some(start));
                }
                self.reports.submitted();
            }
            if submitted && self.overlay.hellwyrm.marks.visible() {
                telemetry::count(if self.overlay.composited_board() {
                    "hellwyrm_gpu"
                } else {
                    "hellwyrm_dc"
                });
                let marks = &self.overlay.hellwyrm.marks;
                telemetry::count(if marks.arrow.is_some() {
                    "hellwyrm_mini_arrow_presented"
                } else if marks.mini {
                    "hellwyrm_mini_points_presented"
                } else {
                    "hellwyrm_world_points_presented"
                });
            }
            if !submitted {
                self.overlay.set_window_active(false);
                if let Some(trace) = warplan_trace {
                    trace.hide();
                }
                self.presented = None;
            } else if let (Some(trace), Some(view), Some(start)) = (
                warplan_trace.as_mut(),
                publication.content.warplan,
                draw_start,
            ) {
                trace.submitted(
                    view,
                    self.overlay.variant_idx,
                    frame
                        .sample
                        .grab_timing
                        .filter(|_| frame.evidence.new_frame),
                    start,
                );
            } else if let Some(trace) = warplan_trace {
                trace.hide();
            }
        }
        if dirty && self.presentation.retry_at.is_none() {
            self.presented = Some((target, display, guidance));
            self.presented_feedback = feedback;
            self.need_redraw = false;
            self.last_hud_tick = Instant::now();
            self.trace_submission(draw, target, overlay_frame, affix_trace);
        }
        Some(dirty)
    }

    fn trace_submission(
        &mut self,
        draw: &Draw<'_>,
        target: capture::WindowTarget,
        overlay_frame: Option<&[u8]>,
        affix_trace: &mut Option<AffixTrace>,
    ) {
        let runtime::Display {
            affixes: affix_views,
            feedback,
            ..
        } = draw.publication.content;
        let draw_start = draw.draw_start;
        if let (Some(trace), Some(draw_start)) = (affix_trace.as_mut(), draw_start) {
            trace.present(
                affix_views,
                draw_start,
                self.last_hud_tick,
                working_set_mb(),
            );
            if let (Some(panel), [Some(_), None]) = (self.overlay.detail_panel, affix_views) {
                trace.write(serde_json::json!({
                    "event": "single_detail", "panel": [panel.x, panel.y, panel.w, panel.h],
                    "overlap": feedback.overlaps(panel),
                }));
            }
            if let (Some(panel), [Some(focus), Some(equipped)]) =
                (self.overlay.detail_panel, affix_views)
            {
                // Opt-in diagnostic only. Never log the raw tooltip or item name.
                let mut comparison = Vec::new();
                focus.append_comparison(equipped, &mut comparison);
                trace.write(serde_json::json!({
                    "event": "comparison", "panel": [panel.x, panel.y, panel.w, panel.h],
                    "overlap": feedback.overlaps(panel), "changes": comparison,
                }));
            }
        }
        if let (Some(dumper), Some(pixels)) = (self.rim_dumper.as_mut(), overlay_frame) {
            dumper.maybe_dump(
                pixels,
                target.width,
                target.height,
                &draw.page.current,
                &self.overlay.rim_records,
                Duration::from_millis(1500),
            );
        }
    }
}
