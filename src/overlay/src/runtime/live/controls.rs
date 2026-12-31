//! Apply selection edits before hotkeys. Only a guide or variant change, a
//! rejected selection, or recovery from it can reset the whole page here.
use super::{Controls, Guide, Layer, Work};
use crate::{
    desktop_session::{DesktopSession, DesktopStatus, OverlayState, Selection},
    load_skill_matcher,
    overlay::OverlayEvent,
    runtime::{Plans, WorkMode},
    telemetry::{self, Level},
};
use std::sync::Arc;

#[derive(Default)]
struct Edit {
    reset_context: bool,
    refresh_core: bool,
}

impl Guide {
    fn selection(&mut self, work: &mut Work, layer: &mut Layer) -> Edit {
        let overlay = &mut layer.overlay;
        let mut edit = Edit::default();
        if let Some(mut update) = self.desktop.as_mut().and_then(DesktopSession::poll) {
            self.revision = update.revision;
            layer.need_redraw = true;
            match update.prepare_update(
                &self.build,
                &self.selection_key,
                self.applied_revision,
                overlay.variant_idx,
            ) {
                Err(error) => {
                    self.error = Some(error.to_owned());
                    edit.reset_context = true;
                }
                Ok(changed) => {
                    let Selection {
                        build: selected,
                        build_key,
                        variant,
                        visible,
                        affix_style,
                        ..
                    } = update;
                    let previous_revision =
                        std::mem::replace(&mut self.applied_revision, self.revision);
                    edit.reset_context =
                        self.error.take().is_some() || changed || overlay.variant_idx != variant;
                    let core = selected.core_affixes.clone();
                    if changed {
                        work.jobs.matcher =
                            load_skill_matcher(&self.assets, &self.hub_dir, &selected);
                        self.build = Arc::new(
                            selected
                                .with_item_power()
                                .with_class_hints()
                                .with_skill_plans(),
                        );
                        self.selection_key = build_key;
                        overlay.set_variants(
                            self.build.variants.iter().map(|v| v.name.clone()).collect(),
                        );
                    }
                    overlay.variant_idx = variant;
                    overlay.visibility.apply_selection(visible);
                    overlay.affix_style = affix_style;
                    if work.jobs.cards.apply_selection(
                        &self.build,
                        variant,
                        core,
                        edit.reset_context,
                    ) {
                        edit.refresh_core = true;
                        overlay.affix_details = false;
                        work.page.affix_help_until = None;
                        work.pace.wake();
                    } else {
                        overlay.republish_target_cards(previous_revision, self.revision);
                    }
                }
            }
        }
        edit
    }

    pub(super) fn poll(&mut self, work: &mut Work, layer: &mut Layer) -> Option<Controls> {
        let was_visible = layer.overlay.visibility.enabled();
        let Edit {
            mut reset_context,
            refresh_core,
        } = self.selection(work, layer);
        let overlay = &mut layer.overlay;
        if self.desktop.as_ref().is_some_and(|d| d.stopping) {
            return None;
        }
        let second = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        if let Some(session) = self
            .desktop
            .as_ref()
            .filter(|_| self.boss_poll != Some(second))
        {
            self.boss_poll = Some(second);
            self.boss_notice = session.boss_notice(second);
        }
        if self.desktop.as_ref().is_some_and(|d| d.read_failed) && self.error.is_none() {
            self.error = Some("无法读取最新配装，已暂停高亮".to_owned());
            reset_context = true;
        }
        let settings = telemetry::desktop_settings();
        let map_options_changed = overlay.hellwyrm.set_options(settings.hellwyrm);
        layer.need_redraw |= map_options_changed;
        if overlay.set_always_show_details(self.desktop.is_some() && settings.always_show_details) {
            layer.need_redraw = true;
            work.page.affix_help_until = None;
        }
        let prior_variant = overlay.variant_idx;
        let cards = work.jobs.cards.views();
        let primary = cards[0].or(cards[1]);
        let has_details = cards[0].is_some_and(|v| v.talisman_slot.is_none());
        let event = match overlay
            .poll_events(has_details, primary.is_some_and(|v| v.choices.len() > 1))
        {
            OverlayEvent::AffixHelp if work.page.mode != WorkMode::Equipment => OverlayEvent::None,
            event => event,
        };
        match event {
            OverlayEvent::Quit => return None,
            OverlayEvent::Changed | OverlayEvent::AffixHelp => layer.need_redraw = true,
            OverlayEvent::None => {}
        }
        if matches!(event, OverlayEvent::Changed | OverlayEvent::AffixHelp) {
            work.jobs.skills.reset();
            work.jobs.paragon.invalidate_background();
            work.pace.wake();
        }
        if prior_variant != overlay.variant_idx {
            reset_context = true;
            work.jobs
                .cards
                .select_sockets(&self.build, overlay.variant_idx);
        }
        work.jobs
            .paragon
            .set_context(&self.build, overlay.variant_idx);
        let variant = &self.build.variants[overlay.variant_idx];
        let has_affix_targets = !variant.gear_affixes.is_empty();
        if reset_context {
            work.plans = Plans::new(&self.build, overlay.variant_idx);
        }
        if reset_context || refresh_core {
            work.readers
                .crafting
                .refresh_core(&mut work.plans.artisan, work.jobs.cards.core_affixes());
        }
        overlay
            .visibility
            .update(self.error.is_none(), work.plans.has_targets);
        let visible = overlay.visibility.enabled();
        if was_visible && !visible {
            overlay.release_surfaces();
        }
        // Input events can coalesce (e.g. Alt comparison and F9). A visibility
        // change must still re-evaluate the mode before polling any card reply.
        layer.need_redraw |= visible != was_visible;
        Some(Controls {
            visible,
            settings,
            has_affix_targets,
            reset_context,
            recheck_map: reset_context
                || !was_visible
                || map_options_changed
                || matches!(event, OverlayEvent::Changed),
            request_help: matches!(event, OverlayEvent::AffixHelp),
        })
    }

    /// Waiting and active ticks report the same selection identity. Delay
    /// reading hero details until a desktop is actually listening.
    pub(super) fn publish(
        &mut self,
        layer: &Layer,
        state: OverlayState,
        game_class: Option<crate::character_class::CharacterClass>,
        reset_character: bool,
        issue: Option<crate::affix::AffixIssue>,
        details: impl FnOnce() -> (
            Option<crate::hero_select::Details>,
            Option<crate::hero_select::Details>,
        ),
    ) {
        if self.last_state != Some(state)
            && telemetry::event(Level::Info, "overlay_state_changed", state.id())
        {
            self.last_state = Some(state);
        }
        if let Some(desktop) = &mut self.desktop {
            let (hero, previous_hero) = details();
            desktop.publish(DesktopStatus {
                session_id: None,
                revision: self.revision,
                bd: self.build.bd.clone(),
                variant: layer.overlay.variant_idx,
                visible: layer.overlay.visibility.enabled(),
                visibility_requested: layer.overlay.visibility.requested(),
                state,
                error: self.error.clone(),
                game_class: game_class.map(|class| class.id()),
                hero,
                previous_hero,
                reset_character,
                affix_issue: issue.map(crate::affix::AffixIssue::message),
            });
        }
    }
}
