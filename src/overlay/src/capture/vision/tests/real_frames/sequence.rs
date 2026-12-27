//! Optional synchronous decisions on a contiguous run of original WGC captures.
//! This does not run a wall clock, supply mouse events or emulate a display.
use super::{ClassFrame, Input};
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
}

pub(super) struct Recording {
    frames: std::vec::IntoIter<Record>,
    tracker: SceneTracker,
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
            frames: frames.into_iter(),
            tracker: SceneTracker::default(),
            mode: WorkMode::Idle,
        })
    }

    pub(super) fn observe(
        &mut self,
        scene: Scene,
        class: ClassFrame<'_>,
        source: (usize, usize),
        expected: Option<Expected>,
        errors: &mut Vec<String>,
    ) -> serde_json::Value {
        let record = self.frames.next().unwrap();
        assert_eq!((record.width, record.height), source);
        let revoked = self.tracker.observe_frame(scene, Some(class));
        // No player state or timed Paragon fade is inferred from a screenshot.
        let access = FrameAccess::new(&self.tracker, true, false);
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
