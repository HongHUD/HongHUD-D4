//! Compose a single immutable display for every draw pass, including fallback
//! retries. Desktop status is derived separately from the same decision.
use super::{
    schedule::{CardPolicy, FrameAccess},
    Page, Plans, WorkMode,
};
use crate::{
    affix::AffixView,
    capture::CaptureStatus,
    desktop_session::OverlayState,
    expertise,
    feedback::{self, Feedback},
    matcher::MatchResult,
    paragon::ParagonView,
    warplan,
};

#[derive(Default, Clone, Copy)]
pub(crate) struct Display<'a> {
    pub pose: MatchResult,
    pub skill_drawer: Option<crate::skill_progress::drawer::Drawer>,
    pub skill_cursor: Option<(i32, i32)>,
    pub paragon: Option<&'a ParagonView>,
    pub warplan: Option<&'a warplan::WarplanView>,
    pub expertise: Option<expertise::View>,
    pub affixes: [Option<&'a AffixView>; 2],
    pub feedback: Feedback,
    pub plans: Option<&'a Plans>,
}

pub(crate) struct Publication<'a> {
    pub show: bool,
    pub guidance: bool,
    pub content: Display<'a>,
}
impl<'a> Publication<'a> {
    pub(crate) fn compose(
        page: &'a Page,
        plans: &'a Plans,
        access: FrameAccess<'_>,
        mouse: Option<(i32, i32)>,
        feedback: Feedback,
        affixes: [Option<&'a AffixView>; 2],
    ) -> Self {
        let show = access.show;
        // A persistent class warning is allowed; stale business marks are not.
        let authorized = access.page();
        let guidance = page.mode != WorkMode::Idle
            && WorkMode::select(authorized, true, false) == page.mode
            && (page.mode != WorkMode::Warplan || page.warplan_view.is_some())
            && (page.mode != WorkMode::Expertise
                || page.expertise_view.is_some()
                || page.panels.mechanic.is_some())
            && feedback.visible_in(authorized, show, false);
        let content = if guidance {
            Display {
                pose: page.current,
                skill_drawer: page.skill_drawer,
                skill_cursor: mouse.and_then(|point| access.skill_cursor(point)),
                feedback,
                affixes,
                paragon: page.paragon_view.as_ref(),
                warplan: page.warplan_view.as_ref(),
                expertise: page.expertise_view,
                plans: Some(plans),
            }
        } else {
            Display::default()
        };
        Self {
            show,
            guidance,
            content,
        }
    }
    /// Keep the underlying page alive. An ordinary tooltip replaces page
    /// guidance except for the independent wheel and rune grid markers.
    pub(crate) fn global_card(
        &mut self,
        scanner: &'a crate::affix::AffixScanner,
        policy: CardPolicy,
    ) {
        if !self.show || policy != CardPolicy::AllowGlobal {
            return;
        }
        let bounds = scanner.card_bounds();
        if bounds.iter().all(Option::is_none) {
            return;
        }
        // A verified foreground card already obscures the underlying page
        // before OCR completes, even when the guide has no matching target.
        self.cover_page();
        self.content.feedback.bounds = bounds;
        let read = scanner.readings();
        if read.views[0].is_some_and(|focus| focus.talisman_slot.is_none())
            && read.status[0] != crate::affix::CardStatus::NoTarget
        {
            self.guidance = true;
            self.content.affixes = read.views;
            self.content.feedback.cards = read.status;
            self.content.feedback.opens_right = scanner.opens_right;
            self.content.feedback.body_edges = scanner.body_edges;
        }
    }

    fn cover_page(&mut self) {
        let feedback = Feedback {
            runes: self.content.feedback.runes,
            talisman: self.content.feedback.talisman,
            ..Default::default()
        };
        self.guidance = feedback.runes.is_some() || feedback.talisman.is_some();
        self.content = Display {
            feedback,
            plans: self.content.plans,
            ..Default::default()
        };
    }

    pub(crate) fn crafting(&mut self, authorized: bool, view: Option<crate::artisan::View>) {
        let feedback = &mut self.content.feedback;
        // The synchronous recipe reader and the OCR worker share one gate.
        // A foreground card can already be visible while it has no OCR view.
        if !authorized || !self.show || feedback.bounds.iter().any(Option::is_some)
            || self.content.affixes.iter().any(Option::is_some)
        {
            if feedback.temper.is_some() || feedback.artisan.is_some() {
                feedback.temper = None;
                feedback.artisan = None;
                self.guidance &= !feedback.empty() || self.content.affixes.iter().any(Option::is_some);
            }
        } else if view.is_some() {
            self.guidance = true;
            feedback.artisan = view;
        }
    }

    pub(crate) fn status(
        &self,
        page: &Page,
        retrying: bool,
        wrong_class: bool,
        scanning_affixes: bool,
        status: CaptureStatus,
        matcher_available: bool,
        size: (usize, usize),
    ) -> OverlayState {
        if retrying {
            OverlayState::RenderError
        } else if wrong_class && self.show {
            OverlayState::ClassMismatch
        } else if let Some(view) = self.content.paragon {
            if view.needs_class_confirmation {
                OverlayState::WaitingParagonClass
            } else if view.observed_board().is_none()
                && view
                    .visible_marks(size.0 as i32, size.1 as i32)
                    .next()
                    .is_none()
            {
                OverlayState::WaitingParagon
            } else {
                OverlayState::ParagonLocked
            }
        } else if scanning_affixes
            || self.content.affixes[0].is_some_and(|card| card.talisman_slot.is_none())
        {
            // The wheel's own card is evidence for the slot, not an equipment result.
            self.content.feedback.state()
        } else if self.content.pose.locked {
            OverlayState::Locked
        } else if matches!(status, CaptureStatus::Error) {
            OverlayState::CaptureError
        } else {
            match page.mode {
                WorkMode::Idle => OverlayState::Idle,
                WorkMode::Temper
                    if self.content.feedback.temper.is_some()
                        || self.content.feedback.artisan.is_some() =>
                {
                    OverlayState::TemperCandidates
                }
                WorkMode::Temper => OverlayState::WaitingTemper,
                WorkMode::Equipment => OverlayState::WaitingEquipment,
                WorkMode::SkillCandidate if !matcher_available => OverlayState::TreeUnavailable,
                WorkMode::SkillCandidate => OverlayState::WaitingTree,
                WorkMode::Paragon => OverlayState::WaitingParagon,
                WorkMode::Expertise
                    if self.content.expertise.is_some()
                        || self.content.feedback.mechanic.is_some() =>
                {
                    OverlayState::ExpertiseTarget
                }
                WorkMode::Expertise => OverlayState::WaitingExpertise,
                WorkMode::SoulShards if self.content.feedback.shards.is_some() => {
                    OverlayState::SoulShardTarget
                }
                WorkMode::SoulShards => OverlayState::WaitingSoulShards,
                WorkMode::Mercenary if self.content.feedback.mercenary.is_some() => {
                    OverlayState::MercenaryTargets
                }
                WorkMode::Mercenary => OverlayState::WaitingMercenary,
                WorkMode::Talisman if self.content.feedback.talisman.is_some() => {
                    OverlayState::TalismanTargets
                }
                WorkMode::Talisman => OverlayState::WaitingTalisman,
                WorkMode::Assignment if self.content.feedback.arsenal.is_some() => {
                    OverlayState::ArsenalTarget
                }
                WorkMode::Assignment if self.content.feedback.assignment.is_some() => {
                    OverlayState::AssignmentTargets
                }
                WorkMode::Assignment => OverlayState::WaitingAssignment,
                WorkMode::Warplan => self
                    .content
                    .warplan
                    .map_or(OverlayState::WaitingWarplan, warplan::WarplanView::state),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        affix::CardStatus,
        scene::{Scene, SceneTracker},
    };

    fn plans() -> Plans {
        let build: crate::BuildData = serde_json::from_value(serde_json::json!({
            "bd":"fixture","title":"display","variants":[{"name":"test","totalPoints":0,"nodes":[]}]
        }))
        .unwrap();
        Plans::new(&build, 0)
    }

    #[test]
    fn a_status_warning_or_a_pending_scene_must_not_publish_card_content() {
        let plans = plans();
        let mut tracker = SceneTracker::default();
        let page = Page {
            mode: WorkMode::Equipment,
            ..Default::default()
        };
        let feedback = Feedback {
            cards: [CardStatus::Reading, CardStatus::Absent],
            ..Default::default()
        };
        for (scene, enabled, wrong, show, marks) in [
            (Scene::Equipment, true, false, true, false),
            (Scene::Equipment, true, false, true, true),
            (Scene::Equipment, true, true, true, false),
            (Scene::Equipment, false, false, false, false),
            (Scene::Equipment, true, false, true, true),
            (Scene::Warplan, true, false, true, false),
            (Scene::Warplan, true, false, true, false),
            (Scene::Disconnected, true, false, false, false),
        ] {
            tracker.observe(scene);
            let result = Publication::compose(
                &page,
                &plans,
                FrameAccess::new(&tracker, enabled, wrong),
                None,
                feedback,
                [None, None],
            );
            assert_eq!((result.show, result.guidance), (show, marks), "{scene:?}");
            assert_eq!(
                result.content.feedback,
                if marks { feedback } else { Feedback::default() }
            );
            if wrong {
                assert_eq!(
                    result.status(
                        &page,
                        false,
                        wrong,
                        true,
                        CaptureStatus::NewFrame,
                        false,
                        (800, 600)
                    ),
                    OverlayState::ClassMismatch
                );
            }
            assert_eq!(
                result.status(
                    &page,
                    true,
                    wrong,
                    true,
                    CaptureStatus::NewFrame,
                    false,
                    (800, 600)
                ),
                OverlayState::RenderError
            );
        }
    }

    #[test]
    fn board_transition_keeps_intent_but_not_last_pose_or_marks() {
        let plans = plans();
        let mut tracker = SceneTracker::default();
        tracker.observe(Scene::Unknown);
        let mut page = Page {
            mode: WorkMode::Paragon,
            paragon_view: Some(Default::default()),
            ..Default::default()
        };
        page.current.locked = true;
        let result = Publication::compose(
            &page,
            &plans,
            FrameAccess::new(&tracker, true, false),
            None,
            Feedback::default(),
            [None, None],
        );
        assert!(result.show && !result.guidance);
        assert!(!result.content.pose.locked && result.content.paragon.is_none());
        assert_eq!(
            result.status(
                &page,
                false,
                false,
                false,
                CaptureStatus::Unchanged,
                true,
                (800, 600)
            ),
            OverlayState::WaitingParagon
        );
    }

    #[test]
    fn desktop_does_not_report_a_retained_branch_after_revocation() {
        let plans = plans();
        let mut tracker = SceneTracker::default();
        tracker.observe(Scene::Warplan);
        tracker.observe(Scene::Warplan);
        let page = Page {
            mode: WorkMode::Warplan,
            warplan_view: Some(warplan::WarplanView {
                branch: Some("branch".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        for (scene, expected) in [
            (Scene::Warplan, OverlayState::MissingWarplan),
            (Scene::Equipment, OverlayState::WaitingWarplan),
        ] {
            tracker.observe(scene);
            let publication = Publication::compose(
                &page,
                &plans,
                FrameAccess::new(&tracker, true, false),
                None,
                Feedback::default(),
                [None; 2],
            );
            assert_eq!(
                publication.content.warplan.is_some(),
                scene == Scene::Warplan
            );
            assert_eq!(
                publication.status(
                    &page,
                    false,
                    false,
                    false,
                    CaptureStatus::NewFrame,
                    true,
                    (1920, 1080)
                ),
                expected
            );
        }
    }

    #[test]
    fn only_an_ordinary_card_overrides_the_wheel_status() {
        let plans = plans();
        let mut tracker = SceneTracker::default();
        tracker.observe(Scene::Talisman);
        tracker.observe(Scene::Talisman);
        let page = Page {
            mode: WorkMode::Talisman,
            ..Default::default()
        };
        let feedback = Feedback {
            talisman: Some(crate::talisman::View {
                locks: 0,
                matched: 0,
                conflicts: 0,
            }),
            cards: [CardStatus::MarkedOnly, CardStatus::Absent],
            ..Default::default()
        };
        // Test the role only. Neither case supplies pixels or a detected position.
        let mut card = AffixView::default();
        for (slot, expected) in [
            (Some(0), OverlayState::TalismanTargets),
            (Some(6), OverlayState::TalismanTargets),
            (None, OverlayState::OtherMarks),
        ] {
            card.talisman_slot = slot;
            let result = Publication::compose(
                &page,
                &plans,
                FrameAccess::new(&tracker, true, false),
                None,
                feedback,
                [Some(&card), None],
            );
            assert_eq!(
                result.status(
                    &page,
                    false,
                    false,
                    false,
                    CaptureStatus::NewFrame,
                    true,
                    (1920, 1080)
                ),
                expected
            );
        }
    }

    #[test]
    fn a_published_recipe_is_not_reported_as_waiting() {
        let plans = plans();
        let mut tracker = SceneTracker::default();
        tracker.observe(Scene::Temper);
        tracker.observe(Scene::Temper);
        let page = Page {
            mode: WorkMode::Temper,
            ..Default::default()
        };
        let mut result = Publication::compose(
            &page,
            &plans,
            FrameAccess::new(&tracker, true, false),
            None,
            Feedback::default(),
            [None; 2],
        );
        let status = |p: &Publication<'_>| {
            p.status(
                &page,
                false,
                false,
                false,
                CaptureStatus::Unchanged,
                true,
                (1920, 1080),
            )
        };
        assert_eq!(status(&result), OverlayState::WaitingTemper);
        result.crafting(false, Some(Default::default()));
        assert_eq!(status(&result), OverlayState::WaitingTemper);
        result.crafting(true, Some(Default::default()));
        assert_eq!(status(&result), OverlayState::TemperCandidates);
        result.crafting(false, None);
        assert!(!result.guidance);
        assert_eq!(status(&result), OverlayState::WaitingTemper);
        result.crafting(true, Some(Default::default()));
        result.cover_page();
        assert_eq!(status(&result), OverlayState::WaitingTemper);
    }

    #[test]
    fn a_foreground_card_hides_the_page_until_verified_without_erasing_it() {
        let plans = plans();
        let mut tracker = SceneTracker::default();
        let scene = Scene::SkillTree(crate::matcher::ViewKind::Panel);
        tracker.observe(scene);
        tracker.observe(scene);
        let mut page = Page {
            mode: WorkMode::SkillCandidate,
            ..Default::default()
        };
        page.current.locked = true;
        let compose = || {
            Publication::compose(
                &page,
                &plans,
                FrameAccess::new(&tracker, true, false),
                Some((5, 8)),
                Feedback::default(),
                [None; 2],
            )
        };
        let mut publication = compose();
        assert!(publication.guidance && publication.content.pose.locked);
        publication.cover_page();
        assert!(!publication.guidance && !publication.content.pose.locked);
        assert!(publication.content.skill_cursor.is_none());
        assert_eq!(
            publication.status(
                &page,
                false,
                false,
                false,
                CaptureStatus::NewFrame,
                true,
                (1920, 1080)
            ),
            OverlayState::WaitingTree
        );
        assert!(compose().content.pose.locked);
        let wheel = crate::talisman::View {
            locks: 0,
            matched: 0,
            conflicts: 0,
        };
        publication.content.feedback.talisman = Some(wheel);
        publication.cover_page();
        assert!(publication.guidance);
        assert_eq!(publication.content.feedback.talisman, Some(wheel));
    }
}

impl Page {
    /// Only the post-update selection is shared with feedback, presentation
    /// and optional readers. A disabled reader cannot start a scan.
    pub(crate) fn feedback<'a>(
        &mut self,
        scanner: &'a crate::affix::AffixScanner,
        scanning_cards: bool,
        request_help: bool,
        now: std::time::Instant,
    ) -> (
        crate::affix::CardReadings<'a>,
        Feedback,
        Option<crate::affix::AffixIssue>,
    ) {
        use std::time::Duration;
        let scanning_affixes = scanning_cards && self.mode == WorkMode::Equipment;
        let readings = if scanning_cards {
            scanner.readings()
        } else {
            Default::default()
        };
        let cards = readings.status;
        if scanning_affixes
            && (cards[0] == crate::affix::CardStatus::NoTarget
                || scanner.issue() == Some(crate::affix::AffixIssue::NoTarget))
        {
            self.affix_help_until = None;
            return (Default::default(), self.panels, None);
        }
        if !scanning_affixes || cards != [crate::affix::CardStatus::Absent; 2] {
            self.affix_help_until = None;
        } else if request_help {
            self.affix_help_until = Some(now + Duration::from_secs(4));
        }
        let affix_issue = scanner
            .issue()
            .or_else(|| {
                self.affix_help_until
                    .filter(|&until| now < until)
                    .map(|_| crate::affix::AffixIssue::NoTooltip)
            })
            .filter(|_| scanning_affixes);
        let feedback = if scanning_affixes {
            feedback::Feedback {
                cards,
                bounds: scanner.card_bounds(),
                opens_right: scanner.opens_right,
                body_edges: scanner.body_edges,
                issue: affix_issue,
                runes: self.panels.runes,
                ..Default::default()
            }
        } else {
            feedback::Feedback {
                cards,
                issue: if scanning_cards {
                    scanner.issue()
                } else {
                    None
                },
                ..self.panels
            }
        };
        (readings, feedback, affix_issue)
    }
}
