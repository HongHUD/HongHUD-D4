//! Inspect options on the production GPU observation, separate from the
//! character/session verdict. An isolated frame cannot vote a second time.
use super::sequence::Recording;
use crate::{
    affix::AffixScanner,
    capture::{CapturePace, Evidence},
    character_class::{CharacterClass, ClassFrame, PanelMatch},
    desktop_session::Selection,
    expertise::{self, mechanics::Reader},
    overlay::Direct2DOverlay,
    paragon::Frame,
    runtime::{
        schedule::{BranchChange, CardTask, FrameAccess},
        Display, Page, Plans, Publication, WorkMode,
    },
    scene::{PanelInput, Scene, SceneTracker},
    skill_progress::identity::Vote,
};
use serde_json::{json, Value};
use std::{path::Path, time::Instant};

pub(super) struct Guide {
    selection: Selection,
    plans: Plans,
    page: Page,
    reader: Reader,
    cards: AffixScanner,
    layer: Option<Direct2DOverlay>,
}

pub(super) fn load_guide() -> Option<Guide> {
    std::env::var_os("D4_REAL_CLASS_GUIDE").map(|path| {
        let mut selection: Selection =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        selection
            .build
            .validate_selection(selection.variant)
            .unwrap();
        selection.build = selection.build.with_item_power().with_class_hints();
        let plans = Plans::new(&selection.build, selection.variant);
        let mut cards = AffixScanner::new(Path::new("../../data"), false);
        cards.apply_selection(
            &selection.build,
            selection.variant,
            selection.build.core_affixes.clone(),
            true,
        );
        Guide {
            selection,
            plans,
            page: Page::default(),
            reader: Reader::default(),
            cards,
            layer: None,
        }
    })
}

// A standalone preview can be conditioned on independent, consistent page
// evidence. Never use the selected guide itself to identify the character.
fn candidate(
    frame: &Frame<'_>,
    scene: Scene,
    class: ClassFrame<'_>,
    vote: Vote,
) -> Option<CharacterClass> {
    let page = expertise::confirmed(None, scene);
    let tree = matches!(scene, Scene::SkillTree(_))
        .then(|| PanelMatch::cold_start(frame, scene))
        .flatten()
        .map(|p| p.hero);
    let from_bar = match vote {
        Vote::Skill(hero) => Some(hero),
        Vote::Conflict => return None,
        Vote::NoIcon => None,
    };
    let mut signals = [page, tree, class.class_tab(), from_bar]
        .into_iter()
        .flatten();
    let hero = signals.next()?;
    signals.all(|c| c == hero).then_some(hero)
}

impl Guide {
    pub(super) fn inspect(
        &mut self,
        frame: &Frame<'_>,
        scene: Scene,
        gpu: Evidence,
        sequence: Option<&Recording>,
    ) -> Value {
        let selection = &self.selection;
        let build = &selection.build;
        let goals = &self.plans.mechanics.goals;
        let enabled = self.plans.has_targets && selection.visible != Some(false);
        let mut class = ClassFrame::new(frame.pixels, frame.width, frame.height).unwrap();
        class.gpu = Some(gpu);
        let input = PanelInput::detect(scene, class);
        let observed = match scene {
            Scene::Expertise | Scene::Mechanic(_) => WorkMode::Expertise,
            Scene::SoulShards => WorkMode::SoulShards,
            Scene::Assignment if build.class_name == "Sorcerer" => WorkMode::Assignment,
            Scene::SkillTree(_) if build.class_name == "Sorcerer" => WorkMode::SkillCandidate,
            _ => WorkMode::Idle,
        };
        let mut cold = SceneTracker::default();
        let (access, hero, allowed) = if let Some(run) = sequence.filter(|_| enabled) {
            let (access, granted) = run.guide_access(&build.class_name);
            (
                access,
                run.class_access().1,
                granted == observed && access.page() == scene,
            )
        } else {
            cold.observe_frame(scene, Some(class));
            let hero = (observed != WorkMode::Idle)
                .then(|| candidate(frame, scene, class, gpu.vote))
                .flatten();
            let mismatch = hero.is_some_and(|c| c.id() != build.class_name);
            (FrameAccess::new(&cold, enabled, mismatch), hero, true)
        };
        let relevant = enabled
            && allowed
            && !goals.is_empty()
            && hero.is_some_and(|c| c.id() == build.class_name);
        let mode = if relevant { observed } else { WorkMode::Idle };
        let page = &mut self.page;
        if sequence.is_none() || page.mode != mode {
            *page = Page {
                mode,
                ..Page::default()
            };
        }
        let start = Instant::now();
        if matches!(mode, WorkMode::Expertise | WorkMode::SoulShards) {
            page.read_panel(
                frame,
                build,
                selection.variant,
                &self.plans,
                hero,
                scene,
                Some(gpu),
                &mut BranchChange::default(),
            );
        }
        let panel_time = start.elapsed();
        // Only original page observations carry over. No pointer metadata or
        // Alt events are available. Use the scanner's no-pointer sentinel and
        // take its current bounds without advancing time or waiting for OCR.
        self.cards.clear();
        let now = Instant::now();
        let pointer = (-1, -1);
        // An adjacent wheel can still own a controller focus. Never let
        // the global fallback outrank an actual, confirmed wheel slot.
        let wheel = self.plans.talisman.as_ref().filter(|plan| {
            access.page() == Scene::Talisman && plan.read_with_evidence(frame, Some(gpu)).is_some()
        });
        let task = CardTask::route(
            access,
            &build.variants[selection.variant].gear_affixes,
            wheel,
            frame,
            pointer,
        );
        let task_name = task.name();
        let global = matches!(task, CardTask::Global(_));
        let local = !global && !matches!(task, CardTask::Skip);
        task.run(
            &mut self.cards,
            Some(gpu),
            frame,
            pointer,
            true,
            None,
            &mut CapturePace::default(),
            now,
        );
        let bounds = self.cards.card_bounds();
        assert!(
            !matches!(
                self.cards.issue(),
                Some(crate::affix::AffixIssue::OcrUnavailable)
            ),
            "the card scanner must be available to verify a foreground veto"
        );
        let card_present = bounds.iter().any(Option::is_some);
        let (readings, feedback, _) = page.feedback(&self.cards, local, false, now);
        let card_us = now.elapsed().as_micros();
        let start = Instant::now();
        let mut published =
            Publication::compose(page, &self.plans, access, None, feedback, readings.views);
        if sequence.is_none() || mode == WorkMode::Idle {
            assert!(
                !published.guidance,
                "an unconfirmed page cannot publish a class option"
            );
        }
        if global {
            published.global_card(&self.cards, access.card_policy());
        }
        let can_read_options =
            relevant && !card_present && published.content.affixes.iter().all(Option::is_none);
        // Stills show the isolated reader's offscreen preview only. For a
        // recording, use the same page authorization as the running overlay.
        let mut display = if sequence.is_some() || !can_read_options {
            published.content
        } else {
            Display {
                feedback: page.panels,
                plans: Some(&self.plans),
                expertise: page.expertise_view,
                ..Default::default()
            }
        };
        let slots =
            can_read_options && matches!(mode, WorkMode::SkillCandidate | WorkMode::Assignment);
        if slots {
            display.plans = Some(&self.plans);
            display.feedback.enchant_slots = Some(scene == Scene::Assignment);
        }
        let owner =
            hero.filter(|_| can_read_options && (slots || display.feedback.mechanic.is_some()));
        // Preserve the reader across a real recording. Poll only on the
        // original observations; completion on this host is not game latency.
        display.feedback.mechanic_marks = match (sequence, owner) {
            (Some(run), _) => self.reader.update(
                frame,
                &self.plans.mechanics,
                owner,
                (access.page(), input),
                true,
                run.observation().2,
            ),
            (None, Some(owner)) => {
                Reader::inspect_once(frame, &self.plans.mechanics, owner, (scene, input))
            }
            (None, None) => Default::default(),
        };
        let read_us = (panel_time + start.elapsed()).as_micros();
        if card_present {
            assert!(
                owner.is_none()
                    && display.expertise.is_none()
                    && display.feedback.shards.is_none()
                    && display.feedback.mechanic.is_none()
                    && display.feedback.enchant_slots.is_none()
                    && display
                        .feedback
                        .mechanic_marks
                        .marks
                        .iter()
                        .all(Option::is_none),
                "foreground card leaked class guidance"
            );
            if global {
                assert_eq!(display.feedback.bounds, bounds, "lost global bounds");
            }
        }
        let paint =
            Direct2DOverlay::inspect_class_paint(&mut self.layer, selection, frame, &display, hero);
        let choices: Vec<_> = goals
            .iter()
            .enumerate()
            .map(|(i, goal)| {
                let mark = display.feedback.mechanic_marks.marks[i];
                json!({
                    "key": goal.key, "art": goal.art.is_some(),
                    "option": mark.map(|m| json!({
                        "selected":m.selected, "similarity_percent":m.confidence,
                        "panel_xywh":[m.rect.x, m.rect.y, m.rect.w, m.rect.h],
                    })),
                })
            })
            .collect();
        json!({
            "guide_class": build.class_name, "variant": selection.variant,
            "source": build.source.as_ref().map(|s| json!({
                "channel":s.channel, "id":build.bd, "revision":s.revision,
            })),
            "raw": build.variants[selection.variant].source.as_ref().and_then(|s| s.fields.get("expertise")),
            "goals": choices, "owner": hero, "input": input,
            "preview": sequence.is_none(), "authorized": format!("{:?}", access.page()),
            "guidance": !card_present && (published.guidance || (sequence.is_some() && slots)),
            "card_task": task_name, "card_present":card_present,
            "card_bounds":bounds.map(|b| b.map(|r| [r.x,r.y,r.w,r.h])),
            "card_policy":format!("{:?}",access.card_policy()), "card_us":card_us,
            "option_reader":owner,
            "weapon": display.expertise.map(|v| v.replay()),
            "shards": display.feedback.shards.map(|v| v.replay()),
            "enchant_anchor": display.feedback.enchant_slots.map(|center| if center { "center" } else { "right" }),
            "read_us":read_us, "paint": paint,
        })
    }
}
