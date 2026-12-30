//! Optional synchronous decisions on a contiguous run of original WGC captures.
//! This does not run a wall clock, supply mouse events or emulate a display.
use super::{ClassFrame, Input};
use crate::{
    character_class::ClassTracker,
    runtime::{
        schedule::{CardPolicy, FrameAccess},
        WorkMode,
    },
    scene::{Scene, SceneTracker},
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(serde::Deserialize)]
struct Record {
    frame_id: u64,
    file: String,
    timestamp_ms: u64,
    window_gen: u64,
    width: usize,
    height: usize,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Expected {
    mode: String,
    pending: bool,
    revoked: Option<bool>,
    show: Option<bool>,
    card_policy: Option<String>,
    can_craft: Option<bool>,
    #[serde(default)]
    trusted: super::identity::Label,
    suspended: Option<bool>,
}

pub(super) struct Recording {
    frames: std::vec::IntoIter<Record>,
    tracker: SceneTracker,
    classes: ClassTracker,
    hero: crate::hero_select::Reader,
    text: Option<std::sync::Arc<crate::panel_text::Engine>>,
    origin: Instant,
    last_observation: Option<Instant>,
    start_ms: u64,
    mode: WorkMode,
}

impl Recording {
    pub(super) fn open(inputs: &[Input]) -> Option<Self> {
        let Some(path) = std::env::var_os("D4_REAL_SEQUENCE").map(PathBuf::from) else {
            assert!(
                inputs.iter().all(|i| i.step.is_none()),
                "step requires original WGC metadata"
            );
            return None;
        };
        let root = path
            .parent()
            .unwrap()
            .join("frames")
            .canonicalize()
            .unwrap();
        let first = Path::new(&inputs[0].path).file_name().unwrap();
        let frames: Vec<Record> = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str::<Record>(s).unwrap())
            .skip_while(|r| first != r.file.as_str())
            .take(inputs.len())
            .collect();
        assert_eq!(inputs.len(), frames.len(), "missing recording metadata");
        for (frame, input) in frames.iter().zip(inputs) {
            assert_eq!(
                root.join(&frame.file),
                Path::new(&input.path).canonicalize().unwrap()
            );
            assert_eq!(
                input.client, inputs[0].client,
                "changed client: start a new segment"
            );
        }
        for pair in frames.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            assert_eq!(a.window_gen, b.window_gen);
            assert_eq!(a.frame_id + 1, b.frame_id, "skipped recorded frame");
            assert!(a.timestamp_ms < b.timestamp_ms, "unverified frame order");
        }
        Some(Self {
            start_ms: frames[0].timestamp_ms,
            origin: Instant::now(),
            last_observation: None,
            classes: ClassTracker::default(),
            hero: Default::default(),
            text: std::env::var_os("D4_LOBBY_OCR").map(|dir| {
                let assets = PathBuf::from(dir);
                crate::panel_text::Engine::new(assets.parent().unwrap().parent().unwrap())
            }),
            frames: frames.into_iter(),
            tracker: SceneTracker::default(),
            mode: WorkMode::Idle,
        })
    }

    pub(super) fn class_locked(&self) -> bool {
        self.classes.trusted().is_some()
    }

    pub(super) fn demand(&self, evidence: crate::capture::Evidence) -> crate::capture::Pixels {
        crate::capture::Request { previous: self.tracker.observed(), ..Default::default() }
            .pixels(Some(evidence))
    }

    pub(super) fn observation(&self) -> (&SceneTracker, crate::character_class::ClassStatus, Instant) {
        (&self.tracker, self.classes.status(), self.last_observation.expect("no current observation"))
    }

    pub(super) fn class_access(
        &self,
    ) -> (FrameAccess<'_>, Option<crate::character_class::CharacterClass>) {
        (
            FrameAccess::new(&self.tracker, true, self.classes.suspended()),
            self.classes.trusted(),
        )
    }

    /// The recording holds the original observations, never a replacement
    /// vote. Apply the same guide/class conflict gate as the live loop.
    pub(super) fn guide_access(&self, class: &str) -> (FrameAccess<'_>, WorkMode) {
        let blocked = self.classes.suspended()
            || self.classes.trusted().is_some_and(|c| c.id() != class);
        let access = FrameAccess::new(&self.tracker, true, blocked);
        (access, if blocked { WorkMode::Idle } else { self.mode })
    }

    pub(super) fn interrupt(&mut self, source: (usize, usize)) -> serde_json::Value {
        let record = self.frames.next().unwrap();
        assert_eq!((record.width, record.height), source);
        self.tracker.interrupt();
        self.last_observation = None;
        self.classes.interrupt_sampling();
        self.hero.clear();
        let access = FrameAccess::new(&self.tracker, false, self.classes.suspended());
        self.mode = access.next_mode(self.mode, || false);
        assert!(!access.show && self.mode == WorkMode::Idle && access.card_policy() == CardPolicy::Skip);
        serde_json::json!({
            "frame_id":record.frame_id, "timestamp_ms":record.timestamp_ms,
            "mode":format!("{:?}", self.mode), "show":access.show,
            "card_policy":format!("{:?}", access.card_policy()),
            "awaiting_game":self.tracker.awaiting_game(), "identity":self.classes.status(),
        })
    }

    pub(super) fn observe(
        &mut self,
        scene: Scene,
        class: ClassFrame<'_>,
        client: &impl crate::capture::FrameSource,
        demand: crate::capture::Pixels,
        details: Option<&[u8]>,
        source: (usize, usize),
        expected: Option<Expected>,
        errors: &mut Vec<String>,
    ) -> serde_json::Value {
        let record = self.frames.next().unwrap();
        assert_eq!((record.width, record.height), source);
        let revoked = if let Some(exit) = demand.reduced_scene() {
            assert_eq!(scene, exit);
            self.tracker.observe_exit(exit, class.gpu.unwrap())
        } else {
            self.tracker.observe_frame(scene, Some(class))
        };
        // Consume direct observations at the original WGC spacing. Do not
        // schedule asynchronous work on the replay machine's wall clock.
        let now = self.origin + Duration::from_millis(record.timestamp_ms - self.start_ms);
        self.last_observation = Some(now);
        if !self.tracker.awaiting_game() || scene.ends_character() {
            self.classes.observe(client, &self.tracker, true, false, now);
        }
        let suspended = self.classes.suspended();
        // Poll only on recorded frames. Completion timing on the replay host
        // cannot be used as a live latency measurement.
        let hero = self.text.as_ref().and_then(|text| {
            self.hero.observe_capture(text, client.frame(), scene, now, details);
            self.hero.status(self.classes.trusted().filter(|_| !self.tracker.awaiting_game()), suspended)
        });
        let access = FrameAccess::new(&self.tracker, true, suspended);
        self.mode = access.next_mode(self.mode, || false);
        let policy = access.card_policy();
        // Eligibility only. This run has no guide, mouse, card or OCR result.
        let can_craft = access.can_craft(self.mode, false);
        if self.tracker.awaiting_game() {
            assert!(self.classes.trusted().is_none());
            assert!(!access.show && self.mode == WorkMode::Idle);
            assert_eq!(policy, CardPolicy::Skip);
            assert!(!can_craft);
        }
        if suspended {
            assert!(self.classes.trusted().is_none());
            assert_eq!(access.page(), Scene::Idle);
            assert_eq!(policy, CardPolicy::Skip);
            assert!(!can_craft);
        }
        let pending = self.tracker.needs_confirmation();
        let mode = format!("{:?}", self.mode);
        let result = serde_json::json!({
            "hero":hero, "frame_id":record.frame_id, "timestamp_ms":record.timestamp_ms,
            "mode":mode, "input":self.tracker.input, "revoked":revoked, "pending":pending,
            "active":format!("{:?}", self.tracker.actionable()),
            "authorized":format!("{:?}", access.page()), "show":access.show,
            "card_policy":format!("{policy:?}"), "can_craft":can_craft,
            "awaiting_game":self.tracker.awaiting_game(),
            "identity":self.classes.status(), "suspended":suspended,
        });
        if let Some(want) = expected {
            want.trusted.check(&record.file, "trusted", self.classes.trusted(), errors);
            if want.mode != mode
                || want.suspended.is_some_and(|v| v != suspended)
                || want.pending != pending
                || want.revoked.is_some_and(|v| v != revoked)
                || want.show.is_some_and(|v| v != access.show)
                || want.can_craft.is_some_and(|v| v != can_craft)
                || want.card_policy.is_some_and(|v| v != format!("{policy:?}"))
            {
                errors.push(format!(
                    "{}: expected mode {}, pending {}, revoke {:?}, got {result}",
                    record.file, want.mode, want.pending, want.revoked
                ));
            }
        }
        result
    }
}
