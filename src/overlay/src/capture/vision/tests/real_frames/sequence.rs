//! Optional synchronous decisions on a contiguous run of original WGC captures.
//! This does not run a wall clock, supply mouse events or emulate a display.
use super::Input;
use crate::{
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
    // Legacy manifests keep their historical labels. No identity is computed.
    #[serde(rename = "trusted")]
    _old_trusted: Option<serde::de::IgnoredAny>,
    #[serde(rename = "suspended")]
    _old_suspended: Option<serde::de::IgnoredAny>,
}

pub(super) struct Recording {
    frames: std::vec::IntoIter<Record>,
    tracker: SceneTracker,
    origin: Instant,
    last_observation: Option<Instant>,
    start_ms: u64,
    mode: WorkMode,
}

impl Recording {
    pub(super) fn open(inputs: &[Input]) -> Option<Self> {
        let Some(path) = std::env::var_os("D4_REAL_SEQUENCE").filter(|p| !p.is_empty()).map(PathBuf::from) else {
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
            frames: frames.into_iter(),
            tracker: SceneTracker::default(),
            mode: WorkMode::Idle,
        })
    }

    pub(super) fn demand(&self, evidence: crate::capture::Evidence, scene: Scene) -> crate::capture::Pixels {
        use crate::capture::{Pixels, Request};
        let previous = self.tracker.observed();
        let pixels = Request { previous, ..Default::default() }.pixels(Some(evidence));
        // Independently check the plan against the full-client classification.
        // These recordings have no F7 or slot request. First entry needs a
        // client, consecutive exit pages need only the current GPU result.
        let expected = match (previous, scene) {
            (Scene::CharacterSelection | Scene::Disconnected, Scene::CharacterSelection) => Pixels::Selection,
            (Scene::CharacterSelection | Scene::Disconnected, Scene::Disconnected) => Pixels::EvidenceOnly,
            _ => Pixels::Client,
        };
        assert_eq!(pixels, expected, "readback for {previous:?} -> {scene:?}");
        pixels
    }

    pub(super) fn observation(&self) -> (&SceneTracker, Instant) {
        (&self.tracker, self.last_observation.expect("no current observation"))
    }

    pub(super) fn access(&self, enabled: bool) -> (FrameAccess<'_>, WorkMode) {
        let access = FrameAccess::new(&self.tracker, enabled);
        (access, if enabled { self.mode } else { WorkMode::Idle })
    }

    pub(super) fn interrupt(&mut self, source: (usize, usize)) -> serde_json::Value {
        let record = self.frames.next().unwrap();
        assert_eq!((record.width, record.height), source);
        self.tracker.interrupt();
        self.last_observation = None;
        let access = FrameAccess::new(&self.tracker, false);
        self.mode = access.next_mode(self.mode, || false);
        assert!(!access.show && self.mode == WorkMode::Idle && access.card_policy() == CardPolicy::Skip);
        serde_json::json!({
            "frame_id":record.frame_id, "timestamp_ms":record.timestamp_ms,
            "mode":format!("{:?}", self.mode), "show":access.show,
            "card_policy":format!("{:?}", access.card_policy()),
            "awaiting_game":self.tracker.awaiting_game(),
        })
    }

    pub(super) fn observe(
        &mut self,
        scene: Scene,
        evidence: crate::capture::Evidence,
        input: &crate::capture::FrameInput<'_>,
        source: (usize, usize),
        mechanic: Option<crate::character_class::CharacterClass>,
        expected: Option<Expected>,
        errors: &mut Vec<String>,
    ) -> serde_json::Value {
        let record = self.frames.next().unwrap();
        assert_eq!((record.width, record.height), source);
        let (observed, revoked) = self.tracker.observe_input(input, evidence, mechanic);
        assert_eq!(scene, observed, "capture plan changed the original scene");
        // Consume direct observations at the original WGC spacing. Do not
        // schedule asynchronous work on the replay machine's wall clock.
        let now = self.origin + Duration::from_millis(record.timestamp_ms - self.start_ms);
        self.last_observation = Some(now);
        let access = FrameAccess::new(&self.tracker, true);
        self.mode = access.next_mode(self.mode, || false);
        let policy = access.card_policy();
        // Eligibility only. This run has no guide, mouse, card or OCR result.
        let can_craft = access.can_craft(self.mode, false);
        if self.tracker.awaiting_game() {
            assert!(!access.show && self.mode == WorkMode::Idle);
            assert_eq!(policy, CardPolicy::Skip);
            assert!(!can_craft);
        }
        let pending = self.tracker.needs_confirmation();
        let mode = format!("{:?}", self.mode);
        let result = serde_json::json!({
            "frame_id":record.frame_id, "timestamp_ms":record.timestamp_ms,
            "mode":mode, "input":self.tracker.input, "revoked":revoked, "pending":pending,
            "active":format!("{:?}", self.tracker.actionable()),
            "authorized":format!("{:?}", access.page()), "show":access.show,
            "card_policy":format!("{policy:?}"), "can_craft":can_craft,
            "awaiting_game":self.tracker.awaiting_game(),
        });
        if let Some(want) = expected {
            if want.mode != mode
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
