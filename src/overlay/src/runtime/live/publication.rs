//! Paint, snapshot and session status are derived from the very same
//! publication. A rejected window check must not reach any of those outputs.
use super::{Cards, Controls, Evidence, Frame, Guide, Layer, Live, Readers, Sample};
use crate::{
    build_data::BuildVariant,
    capture::{get_mouse_state, CaptureStatus, GameWindows},
    character_class,
    paragon::{self, ParagonGuide},
    runtime::{self, schedule::FrameAccess, Page, Plans, Publication},
    scene::Scene,
    scene_report,
};
use std::time::{Duration, Instant};

/// Paint only borrows the immutable inputs. Retries cannot run readers again.
pub(super) struct Draw<'a> {
    pub guide: &'a Guide,
    pub page: &'a Page,
    pub cards: &'a Cards,
    pub publication: &'a Publication<'a>,
    pub draw_start: Option<Instant>,
    pub refresh: bool,
    card_present: bool,
    craft_active: bool,
}

impl Live {
    pub(super) fn dispatch(&mut self, controls: &Controls, sample: &Sample, evidence: &Evidence) {
        let work = &mut self.work;
        let layer = &mut self.layer;
        let surface = &mut self.surface;
        let guide = &mut self.guide;
        let scenes = &surface.observations.scenes;
        let access = FrameAccess::new(
            scenes,
            controls.visible && evidence.usable && guide.error.is_none(),
            evidence.blocked,
        );
        let frame = Frame {
            sample,
            evidence,
            access,
            scenes,
            classes: &surface.observations.classes,
            pixels: &surface.pixels,
            capturer: &surface.capturer,
        };
        frame.update_context(controls, guide, work, layer, &mut surface.mismatch_since);
        let target = sample.active.target;
        let client = evidence.usable && frame.capturer.reduced_scene().is_none();
        let (paragon_redraw, cards) = if client {
            let redraw = frame.update_page(guide, work, layer, &mut surface.observations.warplan);
            (redraw, frame.read_cards(guide, work, layer))
        } else {
            // A repeated exit or failed capture has no client to lend to readers.
            (false, frame.without_client(work, layer))
        };
        let (readings, feedback, affix_issue) = work.page.feedback(
            &work.jobs.cards,
            cards.panel,
            controls.request_help,
            Instant::now(),
        );
        if client {
            frame.track_skills(
                &mut work.page,
                &mut work.jobs.matcher,
                &mut work.jobs.skills,
                &mut work.pace,
                layer,
                surface.failed,
            );
        }
        let variant = &guide.build.variants[layer.overlay.variant_idx];
        let refresh = frame.refresh_hud(controls, layer, &mut work.page, &mut work.jobs.paragon);
        let draw_start =
            (work.affix_trace.is_some() || work.jobs.warplan_trace.is_some()).then(Instant::now);
        let mut publication = runtime::Publication::compose(
            &work.page,
            &work.plans,
            frame.access,
            sample.local,
            feedback,
            readings.views,
        );
        if cards.global {
            publication.global_card(&work.jobs.cards, frame.access.card_policy());
        }
        // A game card may already cover the page while OCR is in flight or
        // when it has no guide target. Its bounds are independent of a match.
        let card_present = work.jobs.cards.card_bounds().iter().any(Option::is_some);
        let craft_active = client && frame.access.can_craft(work.page.mode, card_present);
        if client {
            let source = surface.pixels.view(target.width, target.height);
            let view = work.readers.crafting.update(
                &work.plans.artisan,
                &source,
                craft_active,
                evidence.new_frame,
                sample.now,
            );
            publication.crafting(craft_active, view);
        }
        // A recheck suspends page jobs. Publish the same instruction as a
        // cold start without authorizing a board search or exposing old marks.
        let waiting_board;
        if publication.show && evidence.game_class.is_none() && frame.classes.suspended() {
            if let Scene::Paragon(field) = frame.scenes.actionable() {
                waiting_board = paragon::ParagonView::waiting_for_class(field);
                publication.content.paragon = Some(&waiting_board);
                publication.guidance = true;
            }
        }
        if client {
            frame.add_skill_marks(
                &mut publication,
                &mut work.readers,
                &work.plans,
                variant,
                card_present,
            );
        }
        let draw = Draw {
            guide,
            page: &work.page,
            cards: &cards,
            publication: &publication,
            draw_start,
            card_present,
            craft_active,
            refresh: refresh || paragon_redraw || cards.changed,
        };
        let Some(dirty) = layer.present(
            &frame,
            &draw,
            &mut self.windows,
            &mut work.jobs.warplan_trace,
            &mut work.affix_trace,
            &mut work.pace,
        ) else {
            // A draw cancelled by foreground change already scheduled its retry.
            return;
        };
        if sample.active.snapshot {
            draw.snapshot(&frame, layer, &mut self.windows, dirty);
        }
        // Opening a new WGC session is not recovery until it provides a usable frame.
        let reported = if surface.failed {
            CaptureStatus::Error
        } else {
            sample.status
        };
        let mut state = publication.status(
            &work.page,
            layer.presentation.retry_at.is_some(),
            evidence.wrong_class,
            cards.equipment,
            reported,
            work.jobs.matcher.is_some(),
            (target.width, target.height),
        );
        if evidence.usable && scenes.exit_check_only() && !scenes.observed().ends_character()
            && layer.presentation.retry_at.is_none()
        {
            state = crate::desktop_session::OverlayState::VisionUnavailable;
        }
        guide.publish(
            layer,
            state,
            evidence.game_class,
            sample.active.game_exited || scenes.awaiting_game(),
            affix_issue,
            || {
                (
                    surface.hero.status(
                        evidence.game_class.filter(|_| !scenes.awaiting_game()),
                        frame.classes.suspended(),
                    ),
                    None,
                )
            },
        );
        frame.wait(work, layer, &cards);
    }
}

impl Draw<'_> {
    fn snapshot(
        &self,
        frame: &Frame<'_>,
        layer: &mut Layer,
        windows: &mut GameWindows,
        dirty: bool,
    ) {
        let sample = frame.sample;
        let target = sample.active.target;
        let evidence = frame.evidence;
        if let Some(home) = self
            .guide
            .home()
            .filter(|_| evidence.usable && frame.capturer.reduced_scene().is_none()
                && windows.foreground() == Some(target))
        {
            let source = frame.pixels.view(target.width, target.height);
            let state = scene_report::Snapshot {
                layer: (self.publication.show && layer.presented.is_some())
                    .then_some(&layer.overlay),
                fresh: evidence.new_frame,
                redrawn: dirty,
                retrying: layer.presentation.retry_at.is_some(),
                decision: Some((frame.access, self.page.mode, self.cards.task)),
                craft_allowed: self.craft_active,
                card_present: self.card_present,
            };
            layer.reports.request(
                home,
                &source,
                &self.publication.content,
                sample.now,
                frame.classes.status(),
                state,
                Some(&self.guide.build.variants[layer.overlay.variant_idx]),
            );
        } else {
            layer.reports.notify("没有可用的游戏画面");
        }
    }
}

impl Frame<'_> {
    fn refresh_hud(
        &self,
        controls: &Controls,
        layer: &Layer,
        page: &mut Page,
        paragon: &mut ParagonGuide,
    ) -> bool {
        let target = self.sample.active.target;
        let evidence = self.evidence;
        let cursor = evidence.cursor();
        let hud_due = page.current.locked
            && layer.last_hud_tick.elapsed() >= Duration::from_millis(250)
            || controls.visible
                && layer
                    .overlay
                    .boss_notice
                    .is_some_and(|badge| badge.pulses())
                && layer.last_hud_tick.elapsed() >= Duration::from_millis(65);
        // Refresh the held layer at submission, including ticks between game captures.
        if let Some(view) = page
            .paragon_view
            .as_mut()
            .filter(|_| evidence.usable && controls.visible)
        {
            let (latest, down) =
                if let Some((x, y, down)) = evidence.pressed.then(get_mouse_state).flatten() {
                    let (x, y) = target.local_pointer(x, y);
                    ((x as f32, y as f32), down)
                } else {
                    (cursor, false)
                };
            let refreshed = paragon.refresh_display(view, latest, down);
            return refreshed || hud_due;
        }
        hud_due
    }

    fn add_skill_marks<'a>(
        &self,
        publication: &mut Publication<'a>,
        readers: &mut Readers,
        plans: &'a Plans,
        variant: &BuildVariant,
        card_present: bool,
    ) {
        let target = self.sample.active.target;
        let frame = self.pixels.view(target.width, target.height);
        let now = self.sample.now;
        let Evidence {
            class_confirmed,
            new_frame,
            game_class,
            ..
        } = *self.evidence;
        let live_bar = self.scenes.gpu.and_then(|g| g.bar_pose);
        let input = self.scenes.input;
        // The sorcerer's enchant slots belong to Skills, not a separate
        // character tab. Don't mistake the same spell in the action bar for
        // a chosen enchantment or draw over a newly opened item tooltip.
        let content = &mut publication.content;
        let read_points = class_confirmed
            && !card_present
            && matches!(self.access.page(), Scene::SkillTree(_))
            && content.pose.locked
            && content.affixes.iter().all(Option::is_none);
        content.feedback.bar_pose = live_bar;
        content.feedback.investment = readers.investment.update(
            &readers.ocr,
            read_points.then_some(variant),
            &frame,
            new_frame,
            now,
        );
        let can_read_options = class_confirmed
            && !card_present
            && content.affixes.iter().all(Option::is_none)
            && !plans.mechanics.goals.is_empty();
        let slots = can_read_options
            && game_class == Some(character_class::CharacterClass::Sorcerer)
            && matches!(self.access.page(), Scene::SkillTree(_) | Scene::Assignment);
        let centered = slots && self.access.page() == Scene::Assignment;
        if slots {
            publication.guidance = true;
            content.plans = Some(plans);
            content.feedback.enchant_slots = Some(centered);
        }
        let owner = game_class
            .filter(|_| can_read_options && (slots || content.feedback.mechanic.is_some()));
        content.feedback.mechanic_marks = readers.options.update(
            &frame,
            &plans.mechanics,
            owner,
            (self.access.page(), input),
            new_frame,
            now,
        );
    }
}
