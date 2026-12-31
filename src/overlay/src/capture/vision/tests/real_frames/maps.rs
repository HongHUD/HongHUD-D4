//! Observe the real page first. Never force a map or splice a minimap crop.
use super::sequence::Recording;
use crate::{
    character_class::{ClassFrame, ClassTracker},
    desktop_session::{DesktopSession, Selection},
    matcher::RectI,
    overlay::Direct2DOverlay,
    paragon::Frame,
    runtime::{
        schedule::{BranchChange, FrameAccess, MapTask},
        Display, Page, Plans, Publication, WorkMode,
    },
    scene::{Scene, SceneTracker},
    scene_report::{Reporter, Snapshot},
};
use serde_json::{json, Value};
use std::{path::PathBuf, time::Instant};

pub(super) struct Replay {
    selection: Selection,
    plans: Plans,
    enabled: bool,
    layer: Option<Direct2DOverlay>,
    ink: bool,
    gameplay_only: bool,
    reports: Option<(Reporter, PathBuf, Vec<String>)>,
}

impl Replay {
    pub(super) fn open() -> Option<Self> {
        let reports = std::env::var_os("D4_REAL_REPORT_DIR").map(|dir| {
            let dir = PathBuf::from(dir);
            assert!(
                dir.read_dir().unwrap().next().is_none(),
                "use an empty diagnostic output directory"
            );
            let ids: Vec<String> = serde_json::from_str(
                &std::env::var("D4_REAL_REPORT_IDS")
                    .expect("supply selected source IDs as a JSON array"),
            )
            .unwrap();
            assert!(
                !ids.is_empty()
                    && ids.iter().all(|s| !s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
            );
            (Reporter::default(), dir, ids)
        });
        let path = std::env::var_os("D4_REAL_MAP_GUIDE");
        assert!(
            reports.is_none() || path.is_some(),
            "a real selection is required"
        );
        let path = path?;
        let selection: Selection = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        selection
            .build
            .validate_selection(selection.variant)
            .unwrap();
        let plans = Plans::new(&selection.build, selection.variant);
        Some(Self {
            enabled: selection.visible != Some(false) && plans.has_targets,
            plans,
            selection,
            layer: None,
            ink: reports.is_some() || std::env::var_os("D4_REAL_MAP_INK").is_some(),
            reports,
            gameplay_only: std::env::var_os("D4_REAL_BOSS_GAMEPLAY_ONLY").is_some(),
        })
    }

    pub(super) fn clear(&mut self) {
        if let Some((report, ..)) = &mut self.reports {
            report.reset();
        }
        if let Some(layer) = &mut self.layer {
            layer.hellwyrm.clear();
            layer.boss_notice = None;
        }
    }

    pub(super) fn finish(&self) {
        if let Some((_, _, remaining)) = &self.reports {
            assert!(
                remaining.is_empty(),
                "unverified diagnostic requests: {remaining:?}"
            );
        }
    }

    pub(super) fn inspect(
        &mut self,
        id: &str,
        frame: &Frame<'_>,
        class: ClassFrame<'_>,
        observed: Scene,
        sequence: Option<&Recording>,
        card_bounds: [Option<RectI>; 2],
    ) -> Value {
        if sequence.is_none() {
            self.clear();
        }
        let selection = &self.selection;
        let layer = self.layer.get_or_insert_with(|| {
            let mut layer =
                Direct2DOverlay::replay_layer(frame, &selection.build, selection.variant);
            layer.hellwyrm.start_replay();
            layer
        });
        let mut single = SceneTracker::default();
        let (tracker, identity, now) = if let Some(seq) = sequence {
            seq.observation()
        } else {
            single.observe_frame(observed, Some(class));
            (&single, ClassTracker::default().status(), Instant::now())
        };
        let owner = sequence.and_then(|s| s.class_access().1);
        let (access, mode) = if let Some(seq) = sequence.filter(|_| self.enabled) {
            seq.guide_access(&selection.build.class_name)
        } else {
            let access = FrameAccess::new(tracker, self.enabled, false);
            (access, access.next_mode(WorkMode::Idle, || false))
        };
        if let Some((report, ..)) = &mut self.reports {
            report.observe(tracker, identity, now, access, mode, "not_run", None, None);
        }
        let task = access.map_task(layer.hellwyrm.enabled(), true, false);
        let start = Instant::now();
        match task {
            MapTask::Clear => {
                layer.hellwyrm.clear();
            }
            MapTask::Observe(scene) => {
                assert_eq!(scene, observed);
                layer.hellwyrm.observe(frame, scene, now);
                layer.hellwyrm.finish_replay(frame, now);
            }
            MapTask::Poll => unreachable!("a verified original is a new capture"),
        }
        let elapsed = start.elapsed().as_micros();
        let mut data = layer.hellwyrm.replay_pose(now);
        data["task"] = json!(format!("{task:?}"));
        data["search_us"] = json!(elapsed);
        data["pin_allowed"] = json!(access.show_boss(false));
        data["hud_only_allowed"] = json!(access.show_boss(true));
        let marks = &layer.hellwyrm.marks;
        if marks.visible() {
            assert_eq!(
                observed,
                if marks.mini {
                    Scene::GameplayHud
                } else {
                    Scene::WorldMap
                },
                "{id}"
            );
            assert!(
                marks.arrow.is_none() || marks.mini && marks.points.is_empty(),
                "{id}"
            );
        }
        let card_present = card_bounds.iter().any(Option::is_some);
        let mut panel = Page {
            mode,
            ..Default::default()
        };
        // For the panel checks use only an authorized, recorded page and
        // current-pixel readings. There is no synthetic click, cursor or vote.
        let mut display = if self.reports.is_some()
            && sequence.is_some()
            && !card_present
            && matches!(
                mode,
                WorkMode::Warplan
                    | WorkMode::Mercenary
                    | WorkMode::Expertise
                    | WorkMode::SoulShards
            ) {
            panel.read_panel(
                frame,
                &selection.build,
                selection.variant,
                &self.plans,
                owner,
                access.page(),
                class.gpu,
                &mut BranchChange::default(),
            );
            Publication::compose(&panel, &self.plans, access, None, panel.panels, [None; 2]).content
        } else {
            Display::default()
        };
        if self.ink && access.show {
            let previous_badge = layer.boss_bounds.filter(|_| sequence.is_some());
            // Display the current offline clock on the isolated overlay only.
            // Its value says nothing about the source capture's wall time.
            layer.boss_notice = access
                .show_boss(self.gameplay_only)
                .then(DesktopSession::current_pinned_badge);
            // Optional geometry check against measured rails only. It does
            // not imply that a game card was published or its OCR finished.
            display.feedback.bounds = card_bounds;
            if let Some((report, ..)) = &mut self.reports {
                layer.replay_submit(&selection.build, frame, &display, owner);
                report.submitted();
            } else {
                layer.replay_paint(&selection.build, frame, &display, owner);
            }
            let pixels = layer.replay_pixels();
            let ink = |x: i32, y: i32, w: i32, h: i32| {
                assert!(
                    x >= 0 && y >= 0 && x + w <= frame.width as i32 && y + h <= frame.height as i32,
                    "{id}"
                );
                (y..y + h)
                    .map(|v| {
                        let first = (v as usize * frame.width + x as usize) * 4;
                        pixels[first..first + w as usize * 4]
                            .chunks_exact(4)
                            .filter(|px| px[3] > 0)
                            .count()
                    })
                    .sum::<usize>()
            };
            let badge = layer.boss_bounds.map(|r| [r.x, r.y, r.w, r.h]);
            let badge_ink = badge.map(|[x, y, w, h]| ink(x, y, w, h));
            assert_eq!(badge.is_some(), layer.boss_notice.is_some(), "{id}");
            assert!(badge_ink.is_none_or(|n| n > 0), "{id}");
            // On the first non-HUD capture, inspect the last actual ink area.
            // Other layers may legitimately occupy that area, so keep the
            // result separate from the authorization and badge bounds.
            let previous_ink = previous_badge
                .filter(|_| badge.is_none())
                .map(|r| ink(r.x, r.y, r.w, r.h));
            let marks = &layer.hellwyrm.marks;
            let centers: Vec<_> = marks
                .points
                .iter()
                .map(|&(x, y)| ink(x - 1, y - 1, 3, 3))
                .collect();
            assert!(
                centers.iter().all(|&n| n > 0),
                "{id}: candidate not painted"
            );
            let arrow_ink = layer.map_arrow.map(|a| {
                let [(x0, y0), (x1, y1), (x2, y2)] = a;
                let (x, y) = (x0.min(x1).min(x2), y0.min(y1).min(y2));
                ink(x, y, x0.max(x1).max(x2) - x + 1, y0.max(y1).max(y2) - y + 1)
            });
            assert!(arrow_ink.is_none_or(|n| n > 0), "{id}: arrow not painted");
            data["paint"] = json!({
                "badge":badge, "badge_ink":badge_ink, "previous_badge_ink":previous_ink, "centers":centers,
                "arrow":layer.map_arrow, "arrow_ink":arrow_ink,
            });
            if self.reports.is_none() && std::env::var_os("D4_REAL_HUD_SURFACE").is_some() {
                data["status_surface"] = json!(layer.verify_status_surface(
                    &selection.build, frame, &display, owner,
                ));
            }
        }
        if let Some((report, root, ids)) = &mut self.reports {
            if let Some(index) = ids.iter().position(|s| s == id) {
                let home = root.join(id);
                std::fs::create_dir(&home).unwrap();
                report.request(
                    &home,
                    frame,
                    &display,
                    now,
                    identity,
                    Snapshot {
                        layer: access.show.then_some(layer),
                        fresh: true,
                        redrawn: access.show,
                        decision: Some((access, mode, "not_run")),
                        card_present,
                        craft_allowed: access.can_craft(mode, card_present),
                        ..Default::default()
                    },
                    Some(&selection.build.variants[selection.variant]),
                );
                data["report"] =
                    report.finish_replay(&home, frame, &display, access.show.then_some(layer));
                ids.swap_remove(index);
            }
        }
        data
    }
}
