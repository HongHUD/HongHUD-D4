//! Validate saved diagnostics as outputs only. Neither PNG is used as a
//! detection input and no expected game state is inferred from it.
use super::{diagnostics_settings, Frame, Path, Reporter};
use serde_json::{json, Value};
use std::{collections::HashMap, fs};

impl Reporter {
    pub(crate) fn finish_replay(
        &mut self,
        home: &Path,
        frame: &Frame<'_>,
        display: &crate::runtime::Display<'_>,
        drawn: Option<&crate::overlay::Direct2DOverlay>,
    ) -> Value {
        self.worker
            .take()
            .expect("report job missing")
            .join()
            .unwrap()
            .unwrap();
        let mut reports = fs::read_dir(home.join(diagnostics_settings::SNAPSHOTS)).unwrap();
        let dir = reports.next().unwrap().unwrap().path();
        assert!(reports.next().is_none() && dir.is_dir());
        let meta: Value =
            serde_json::from_slice(&fs::read(dir.join("scene.json")).unwrap()).unwrap();
        let last = self.history.back().unwrap();
        assert_eq!(meta["capture"], "original_replay");
        assert_eq!(meta["frame_id"], last.frame_id);
        assert_eq!(meta["format"], 3);
        assert_eq!(meta["fresh"], true);
        assert_eq!(meta["source_time_100ns"], json!(last.source_time_100ns));
        assert_eq!(meta["layer_drawn"], drawn.is_some());
        assert_eq!(meta["submission_id"], json!(last.last_submission));
        assert_eq!(
            meta["submission_frame_id"],
            json!(drawn.map(|_| last.frame_id))
        );
        assert_eq!(meta["identity"], json!(last.identity));
        assert_eq!(
            meta["expertise_badge_visible"],
            json!(display.expertise.map(|view| view.badge_visible)),
        );
        if let Some(guide) = display.warplan {
            let plan = &meta["warplan"];
            assert_eq!(plan["branch"], json!(guide.branch));
            assert_eq!(plan["level"], json!(guide.level));
            assert_eq!(plan["available"], json!(guide.available));
            let nodes = plan["nodes"].as_array().unwrap();
            assert_eq!(nodes.len(), guide.marks.len());
            for (node, mark) in nodes.iter().zip(&guide.marks) {
                assert_eq!(node["id"], mark.id);
                assert_eq!(node["center"], json!([mark.x, mark.y]));
                assert_eq!(node["target"], mark.target);
                assert_eq!(node["current"], json!(mark.current));
                assert_eq!(node["locked"], json!(mark.locked));
            }
        } else {
            assert!(meta["warplan"].is_null());
        }
        let page = display.feedback.mercenary.map(|view| {
            use crate::mercenary_panel::View;
            match view {
                View::Home(_) => "home",
                View::Tree(_) => "tree",
                View::Reinforcement(_) => "reinforcement",
            }
        });
        assert_eq!(meta["mercenary"]["page"], json!(page));
        let decision = &meta["decision"];
        assert_eq!(decision["authorized"], format!("{:?}", last.authorized));
        assert_eq!(decision["mode"], format!("{:?}", last.mode));
        assert_eq!(decision["card_policy"], format!("{:?}", last.policy));
        assert_eq!(decision["card_task"], last.task);
        assert_eq!(
            decision["card_present"],
            display.feedback.bounds.iter().any(Option::is_some)
        );
        assert_eq!(
            meta["history"].as_array().unwrap().len(),
            self.history.len()
        );
        assert!(self.history.len() <= 12);
        for (row, seen) in meta["history"]
            .as_array()
            .unwrap()
            .iter()
            .zip(&self.history)
        {
            assert_eq!(row["frame_id"], seen.frame_id);
            assert_eq!(row["last_submission_id"], json!(seen.last_submission));
            assert_eq!(row["observed"], format!("{:?}", seen.observed));
            assert_eq!(row["stable"], format!("{:?}", seen.stable));
            assert_eq!(row["pending"], seen.pending);
            assert_eq!(row["authorized"], format!("{:?}", seen.authorized));
            assert_eq!(row["panel_input"], json!(seen.input));
            assert_eq!(row["identity"], json!(seen.identity));
        }
        assert_eq!(
            meta["evidence"]["whispers_pixels"],
            json!(last.gpu.and_then(|g| g.whispers))
        );
        assert_eq!(
            meta["evidence"]["action_bar_pixels"],
            json!(last.gpu.and_then(|g| g.bar_pose))
        );
        let (width, height) = (frame.width, frame.height);
        assert_eq!(meta["width"], width);
        assert_eq!(meta["height"], height);
        if let Some(gpu) = last.gpu {
            for (key, score) in ["life", "action_bar", "resource", "minimap"]
                .iter()
                .zip(gpu.hud_scores)
            {
                assert_eq!(
                    meta["evidence"]["hud_textures"][*key]
                        .as_f64()
                        .map(|n| n as f32),
                    Some(score),
                    "mismatched HUD score for {key}"
                );
            }
            let scores =
                crate::skill_progress::identity::scores(frame.pixels, width, height, gpu.bar_pose);
            let saved: [Option<f32>; 6] =
                serde_json::from_value(meta["skill_icon_confidence"].clone()).unwrap();
            assert_eq!(saved, scores);
        }
        let mut edges = HashMap::new();
        let boxes: Vec<(String, [i32; 4])> =
            serde_json::from_value(meta["boxes_xywh"].clone()).unwrap();
        let rect = |r: crate::matcher::RectI| [r.x, r.y, r.w, r.h];
        let by_kind = |kind: &str| {
            boxes
                .iter()
                .filter(|(label, _)| label == kind)
                .map(|(_, r)| *r)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            by_kind("world_boss"),
            drawn
                .and_then(|layer| layer.boss_bounds)
                .map(rect)
                .into_iter()
                .collect::<Vec<_>>()
        );
        assert_eq!(
            by_kind("card"),
            display
                .feedback
                .bounds
                .into_iter()
                .flatten()
                .map(rect)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            by_kind("warplan").len(),
            display.warplan.map_or(0, |v| v.marks.len())
        );
        assert_eq!(
            by_kind("mercenary_match").len() + by_kind("mercenary_target").len(),
            display
                .feedback
                .mercenary
                .map_or(0, |v| v.marks().into_iter().flatten().count())
        );
        for (label, [x, y, w, h]) in &boxes {
            let rgb = if label == "affix" {
                [255, 206, 45, 255]
            } else {
                [25, 245, 240, 255]
            };
            let (l, t) = ((*x).max(0), (*y).max(0));
            let (r, b) = (
                x.saturating_add(*w).min(width as i32),
                y.saturating_add(*h).min(height as i32),
            );
            if l >= r || t >= b {
                continue;
            }
            for u in l..r {
                for v in [t, b - 1] {
                    edges.insert(v as usize * width + u as usize, rgb);
                }
            }
            for v in t..b {
                for u in [l, r - 1] {
                    edges.insert(v as usize * width + u as usize, rgb);
                }
            }
        }
        let load = |name: &str| {
            let im = image::open(dir.join(name)).unwrap().into_rgba8();
            assert_eq!(im.dimensions(), (width as u32, height as u32));
            im
        };
        let game = load("game.png");
        let annotated = load("locations.png");
        for (i, (original, (pixel, location))) in frame
            .pixels
            .chunks_exact(4)
            .zip(game.pixels().zip(annotated.pixels()))
            .enumerate()
        {
            let rgb = [original[2], original[1], original[0], 255];
            assert_eq!(pixel.0, rgb, "source pixel {i}");
            assert_eq!(
                location.0,
                edges.get(&i).copied().unwrap_or(rgb),
                "annotation pixel {i}"
            );
        }
        json!({"checked_pixels":width*height, "edge_pixels":edges.len(), "boxes":boxes.len(),
            "frame_id":last.frame_id, "history":self.history.len(),
            "submission_frame_id":meta["submission_frame_id"], "submission_id":meta["submission_id"],
            "presentation":meta["presentation"]})
    }
}
