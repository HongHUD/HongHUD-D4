//! Compare the two crafting readers on the same client. The optional OCR is
//! synchronous even when a foreground card vetoes publication. Never turn a
//! single frame into two votes or claim a latency for asynchronous delivery.
use super::sequence::Recording;
use crate::{
    affix::AffixScanner,
    affix_card::CardLocator,
    artisan::replay::Reading,
    capture::CapturePace,
    character_class::ClassFrame,
    desktop_session::Selection,
    matcher::RectI,
    native_ocr::OcrWorker,
    overlay::Direct2DOverlay,
    paragon::Frame,
    runtime::{
        schedule::{CardTask, FrameAccess},
        Page, Plans, Publication, WorkMode,
    },
    scene::{Scene, SceneTracker},
};
use serde_json::{json, Value};
use std::{fs, path::Path, time::Instant};

pub(super) struct Replay {
    selection: Selection,
    plans: Plans,
    cards: AffixScanner,
    paint: bool,
    canvas: Option<Direct2DOverlay>,
}

impl Replay {
    pub(super) fn open() -> Option<Self> {
        let path = std::env::var_os("D4_REAL_CRAFT_GUIDE")?;
        assert!(
            std::env::var_os("D4_REAL_OCR").is_some(),
            "crafting requires D4_REAL_OCR"
        );
        let mut selection: Selection = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let index = selection.variant;
        selection.build.validate_selection(index).unwrap();
        selection.build = selection.build.with_item_power();
        let build = &selection.build;
        let plans = Plans::new(build, index);
        let mut cards = AffixScanner::new(Path::new("../../data"), false);
        cards.apply_selection(build, index, build.core_affixes.clone(), true);
        Some(Self {
            selection,
            plans,
            cards,
            canvas: None,
            paint: std::env::var_os("D4_REAL_CRAFT_INK").is_some(),
        })
    }

    fn detail(
        &mut self,
        frame: &Frame<'_>,
        class: ClassFrame<'_>,
        scene: Scene,
        reading: Option<&Reading>,
        sequence: Option<&Recording>,
    ) -> Value {
        let build = &self.selection.build;
        let index = self.selection.variant;
        let variant = &build.variants[index];
        let enabled = self.plans.has_targets && self.selection.visible != Some(false);
        let mut cold = SceneTracker::default();
        let (access, mode) = if let Some(recording) = sequence.filter(|_| enabled) {
            recording.guide_access(&build.class_name)
        } else {
            cold.observe_frame(scene, Some(class));
            let access = FrameAccess::new(&cold, enabled, false);
            (access, access.next_mode(WorkMode::Idle, || false))
        };

        // Only the recording carries page history. Sample the card bounds
        // from this original alone, without a previous card, cursor or Alt.
        self.cards.clear();
        let pointer = (-1, -1);
        let mut page = Page {
            mode,
            ..Page::default()
        };
        let template = self.plans.recipes.read(frame);
        if mode == WorkMode::Temper {
            page.panels.temper = template;
        }
        let now = Instant::now();
        let task = CardTask::route(access, &variant.gear_affixes, None, frame, pointer);
        let task_name = task.name();
        let global = matches!(task, CardTask::Global(_));
        let local = matches!(task, CardTask::Equipment(..));
        task.run(
            &mut self.cards,
            class.gpu,
            frame,
            pointer,
            true,
            None,
            &mut CapturePace::default(),
            now,
        );
        let bounds = self.cards.card_bounds();
        let card_present = bounds.iter().any(Option::is_some);
        let (readings, feedback, _) = page.feedback(&self.cards, local, false, now);
        let mut publication =
            Publication::compose(&page, &self.plans, access, None, feedback, readings.views);
        if global {
            publication.global_card(&self.cards, access.card_policy());
        }
        let authorized = access.can_craft(mode, card_present);
        let (candidate, comparison) = reading
            .map(|r| r.inspect(frame, &self.plans.artisan))
            .map_or((None, None), |(view, details)| (view, Some(details)));
        publication.crafting(authorized, candidate);
        let display = &publication.content;
        assert!(
            !card_present || !authorized,
            "foreground card permitted crafting"
        );
        assert!(
            authorized || (display.feedback.artisan.is_none() && display.feedback.temper.is_none()),
            "unauthorized crafting marks"
        );
        let paint = (self.paint && publication.show).then(|| {
            self.canvas
                .get_or_insert_with(|| Direct2DOverlay::replay_layer(frame, build, index))
                .inspect_craft_paint(
                    build,
                    frame,
                    display,
                    sequence.and_then(|s| s.class_access().1),
                )
        });

        // Independent geometry is diagnostic only. Do not use an unordered
        // candidate to bypass the controller or page confirmation rules.
        let rect = |r: RectI| [r.x, r.y, r.w, r.h];
        let candidate_cards = CardLocator::default()
            .unordered(frame.pixels, (frame.width, frame.height))
            .map(|c| [Some(rect(c.hovered)), c.equipped.map(rect)]);
        let source = build.source.as_ref();
        json!({
            "guide":{"channel":source.map(|s|&s.channel),"id":build.bd,
                "revision":source.map(|s|&s.revision),"variant":index},
            "recorded":sequence.is_some(),"mode":format!("{mode:?}"),
            "page":format!("{:?}",access.page()),"card_task":task_name,
            "card_bounds":bounds.map(|r|r.map(rect)), "raw_cards":candidate_cards,
            "can_craft":authorized,"comparison":comparison,
            "recipe_lines":template.map(|v|v.lines().collect::<Vec<_>>()),
            "published": if display.feedback.artisan.is_some() {"ocr"}
                else if display.feedback.temper.is_some() {"template"} else {"none"},
            "paint":paint
        })
    }
}

pub(super) fn inspect(
    frame: &Frame<'_>,
    class: ClassFrame<'_>,
    scene: Scene,
    worker: Option<&mut OcrWorker>,
    replay: Option<&mut Replay>,
    sequence: Option<&Recording>,
) -> (Option<Value>, Option<Value>) {
    let read = worker.and_then(|p| Reading::new(frame, p));
    let labels = read.as_ref().map(|r| r.labels(frame.height));
    let detail = replay.map(|r| r.detail(frame, class, scene, read.as_ref(), sequence));
    (labels, detail)
}
