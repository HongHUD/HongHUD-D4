//! User-initiated, local-only evidence. The rolling history contains decisions,
//! never screenshots, OCR text, account names, paths or guide identifiers.
use crate::{
    character_class::{ClassFrame, ClassStatus},
    diagnostics_settings,
    matcher::RectI,
    paragon::Frame,
    runtime::{
        schedule::{CardPolicy, FrameAccess},
        Display, WorkMode,
    },
    scene::Scene,
};
use serde_json::json;
use std::{
    collections::VecDeque,
    fs, io,
    path::Path,
    thread::JoinHandle,
    time::{Duration, Instant},
};

#[cfg(test)]
mod replay;

#[derive(Clone, Copy)]
struct Sample {
    frame_id: u64,
    source_time_100ns: Option<i64>,
    capture: Option<crate::capture::Receipt>,
    last_submission: Option<u64>,
    at: Instant,
    observed: Scene,
    gpu: Option<crate::capture::Evidence>,
    input: crate::scene::PanelInput,
    stable: Scene,
    pending: bool,
    awaiting_game: bool,
    authorized: Scene,
    mode: WorkMode,
    policy: CardPolicy,
    task: &'static str,
    identity: ClassStatus,
}

/// A valid desktop layer can outlive the pixels that produced it. A retained
/// submission isn't proof that the latest capture was rendered.
#[derive(Default)]
pub(crate) struct Snapshot<'a> {
    pub layer: Option<&'a crate::overlay::Direct2DOverlay>,
    pub fresh: bool,
    pub redrawn: bool,
    pub retrying: bool,
    pub decision: Option<(FrameAccess<'a>, WorkMode, &'static str)>,
    pub craft_allowed: bool,
    pub card_present: bool,
}

#[derive(Clone, Copy)]
struct Submission {
    id: u64,
    frame_id: u64,
}

fn presentation_state(
    frame_id: u64,
    receipt: Option<Submission>,
    redrawn: bool,
    retrying: bool,
) -> (&'static str, bool) {
    match receipt {
        _ if retrying => ("retrying", false),
        None => ("none", false),
        Some(s) if s.frame_id != frame_id => ("retained", false),
        Some(_) if redrawn => ("submitted", true),
        Some(_) => ("reused", true),
    }
}

#[derive(Default)]
pub(crate) struct Reporter {
    history: VecDeque<Sample>,
    frame_id: u64,
    submission_id: u64,
    last: Option<Submission>,
    worker: Option<JoinHandle<io::Result<()>>>,
    message: Option<(&'static str, Instant)>,
    notice_presented: bool,
}

impl Reporter {
    pub fn reset(&mut self) {
        self.history.clear();
        self.last = None;
    }

    pub fn observe(
        &mut self,
        tracker: &crate::scene::SceneTracker,
        identity: ClassStatus,
        at: Instant,
        access: FrameAccess<'_>,
        mode: WorkMode,
        task: &'static str,
        source_time_100ns: Option<i64>,
        capture: Option<crate::capture::Receipt>,
    ) {
        if self.history.len() == 12 {
            self.history.pop_front();
        }
        self.frame_id += 1;
        self.history.push_back(Sample {
            frame_id: self.frame_id,
            source_time_100ns,
            capture,
            last_submission: None,
            at,
            observed: tracker.observed(),
            gpu: tracker.gpu,
            input: tracker.input,
            stable: tracker.stable(),
            pending: tracker.needs_confirmation(),
            awaiting_game: tracker.awaiting_game(),
            authorized: access.page(),
            mode,
            policy: access.card_policy(),
            task,
            identity,
        });
    }

    /// Called after a successful submission, including a redraw on cached
    /// pixels. Hidden, cancelled and failed draws do not receive an ID.
    pub fn submitted(&mut self) {
        self.notice_presented = true;
        let Some(frame) = self.history.back_mut() else { return };
        self.submission_id += 1;
        frame.last_submission = Some(self.submission_id);
        self.last = Some(Submission { id: self.submission_id, frame_id: frame.frame_id });
    }

    pub fn notify(&mut self, text: &'static str) {
        self.message = Some((text, Instant::now() + Duration::from_secs(3)));
        self.notice_presented = false;
    }

    /// A hidden or failed HUD must not swallow a diagnostic response. Only
    /// the notification is redirected, never the snapshot or business marks.
    pub fn poll(
        &mut self,
        now: Instant,
        can_draw: bool,
        tray: impl FnOnce(&'static str),
    ) -> Option<&'static str> {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            let saved = matches!(self.worker.take().unwrap().join(), Ok(Ok(())));
            self.notify(if saved {
                "诊断包已保存"
            } else {
                "诊断包保存失败，请检查可用空间和目录权限"
            });
        }
        let (text, until) = self.message?;
        if can_draw && now < until {
            return Some(text);
        }
        self.message = None;
        if !self.notice_presented && now < until {
            tray(text);
        }
        None
    }

    pub fn request(
        &mut self,
        home: &Path,
        frame: &Frame<'_>,
        display: &Display<'_>,
        now: Instant,
        identity: ClassStatus,
        snapshot: Snapshot<'_>,
        variant: Option<&crate::build_data::BuildVariant>,
    ) {
        if self.worker.is_some() {
            self.notify("诊断包正在保存");
            return;
        }
        let (w, h) = (frame.width, frame.height);
        let Some(latest) = self.history.back() else {
            self.notify("没有可用的游戏画面");
            return;
        };
        if w == 0 || h == 0
            || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(frame.pixels.len())
        {
            self.notify("没有可用的游戏画面");
            return;
        }
        let receipt = snapshot.layer.and(self.last).filter(|_| !snapshot.retrying);
        let (presentation, same_frame) = presentation_state(
            latest.frame_id, receipt, snapshot.redrawn, snapshot.retrying,
        );
        let drawn = snapshot.layer.filter(|_| same_frame);
        let mut boxes = Vec::new();
        let mut add = |name: &'static str, r: RectI| {
            if r.w > 0 && r.h > 0 {
                boxes.push((name, [r.x, r.y, r.w, r.h]));
            }
        };
        use crate::ui_layout::Anchor;
        let (width, height) = (w as i32, h as i32);
        let mapped = |anchor: Anchor, r: RectI| {
            let (x, y) = anchor.xy(width, height, r.x, r.y);
            let (right, bottom) = anchor.xy(width, height, r.x + r.w, r.y + r.h);
            RectI {
                x,
                y,
                w: right - x,
                h: bottom - y,
            }
        };
        let disc = |x: i32, y: i32, r: i32| RectI {
            x: x - r,
            y: y - r,
            w: r * 2,
            h: r * 2,
        };
        let bar = |x: i32, y: i32, w: i32| RectI {
            x,
            y: y - 22,
            w,
            h: 25,
        };
        let feedback = display.feedback;
        if let Some(runes) = feedback.runes {
            for rect in runes
                .boxes(width, height)
                .filter(|&r| !feedback.overlaps(r))
            {
                add("rune", rect);
            }
        }
        if let (Some(wheel), Some(plan)) = (
            feedback.talisman,
            display.plans.and_then(|p| p.talisman.as_ref()),
        ) {
            for (i, &(x, y)) in crate::talisman::SLOTS.iter().enumerate() {
                if plan.slots[i].is_none() {
                    continue;
                }
                let kind = if wheel.confirmed(i, display.affixes[0]) {
                    "charm_match"
                } else {
                    "charm_slot"
                };
                add(kind, mapped(Anchor::Right, disc(x, y, 44)));
                let (x, y) = crate::talisman::LABELS[i];
                add(
                    "charm_goal",
                    mapped(
                        Anchor::Right,
                        disc(
                            x,
                            y,
                            if i == 0 {
                                24
                            } else if i == 4 {
                                31
                            } else {
                                38
                            },
                        ),
                    ),
                );
            }
        }
        if let Some(view) = feedback.mercenary {
            use crate::mercenary_panel::Mark;
            for m in view.marks().into_iter().flatten() {
                let (r, met) = match m {
                    Mark::Line { x, y, w, matched } => (bar(x, y, w), matched),
                    Mark::Ring {
                        x,
                        y,
                        radius,
                        matched,
                    } => (disc(x, y, radius), matched),
                };
                add(
                    if met {
                        "mercenary_match"
                    } else {
                        "mercenary_target"
                    },
                    mapped(Anchor::Right, r),
                );
            }
        }
        if let Some(view) = feedback.arsenal {
            add("arsenal", mapped(Anchor::Center, disc(view.x, view.y, 16)));
        }
        let mut scores = Vec::new();
        let anchor = if feedback.enchant_slots == Some(true) {
            Anchor::Center
        } else {
            Anchor::Right
        };
        for m in feedback.mechanic_marks.marks.into_iter().flatten() {
            add(
                if m.matched() {
                    "class_choice_match"
                } else {
                    "class_choice"
                },
                mapped(anchor, m.rect),
            );
            scores.push(m.confidence);
        }
        if let Some((x, y, w)) = display
            .expertise
            .map(|v| v.line())
            .or_else(|| feedback.shards.map(|v| v.line()))
        {
            add("class_target", mapped(Anchor::Right, bar(x, y, w)));
        }
        if let Some((x, y, w, _)) = feedback.shards.and_then(|v| v.fragment_line()) {
            add("fragment", mapped(Anchor::Right, bar(x, y, w)));
        }
        if let Some(value) = feedback.investment {
            add("skill_contribution", value.rect);
        }
        if let Some(view) = feedback.artisan {
            for mark in view.marks.into_iter().flatten() {
                use crate::artisan::Ink;
                add(
                    match mark.ink {
                        Ink::Pending => "craft_target",
                        Ink::Met => "craft_match",
                        Ink::Ordinary => "enchant_candidate",
                        Ink::Core => "enchant_core",
                    },
                    mark.rect,
                );
            }
        } else if let Some(view) = feedback.temper {
            for (x, y, w) in view.lines() {
                add("recipe", mapped(Anchor::Left, bar(x, y, w)));
            }
        }
        if let Some(rect) = display.skill_drawer {
            add("skill_drawer", rect.panel);
            add("skill_arrow", rect.arrow);
            add("skill_legend", rect.legend);
        }
        let mut rim_scores = Vec::new();
        if let Some(drawn) = drawn {
            if let Some(rect) = drawn.detail_panel {
                add("target_card", rect);
            }
            if let Some(rect) = drawn.boss_bounds {
                add("world_boss", rect);
            }
            if let Some(arrow) = drawn.map_arrow {
                let [x, y] = [
                    arrow.iter().map(|p| p.0).min().unwrap(),
                    arrow.iter().map(|p| p.1).min().unwrap(),
                ];
                add(
                    "minimap_arrow",
                    RectI {
                        x: x - 2,
                        y: y - 2,
                        w: arrow.iter().map(|p| p.0).max().unwrap() - x + 4,
                        h: arrow.iter().map(|p| p.1).max().unwrap() - y + 4,
                    },
                );
            }
            let worms = &drawn.hellwyrm.marks;
            for &(x, y) in &worms.points {
                add(
                    if worms.mini {
                        "minimap_candidate"
                    } else {
                        "map_candidate"
                    },
                    disc(x, y, worms.radius),
                );
            }
            if display.pose.locked {
                for rec in &drawn.rim_records {
                    if let Some([x, y, rx, ry]) = rec.rim {
                        add(
                            "skill",
                            RectI {
                                x: (x - rx).round() as i32,
                                y: (y - ry).round() as i32,
                                w: (2. * rx).round() as i32,
                                h: (2. * ry).round() as i32,
                            },
                        );
                        rim_scores.push(rec.quality);
                    }
                }
            }
        }
        if let (Some(view), Some(variant)) = (feedback.assignment, variant) {
            for (rect, _) in view.marks(variant) {
                add("assignment", rect);
            }
        }
        for rect in display.feedback.bounds.into_iter().flatten() {
            add("card", rect);
        }
        // Wheel confirmations are represented by charm_match at the slot.
        for view in display
            .affixes
            .into_iter()
            .flatten()
            .filter(|v| v.talisman_slot.is_none())
        {
            for &r in &view.rows {
                add("affix", r);
            }
        }
        if let Some(rect) = display.pose.clip_rect {
            add("skills", rect);
        }
        if let Some(board) = display.paragon {
            add("board", board.clip);
            for &r in &board.controls {
                add("board_control", r);
            }
            if let Some(r) = board.orientation_ok {
                add("board_orientation", r);
            }
            for (m, (x, y)) in board.visible_marks(w as i32, h as i32) {
                let d = m.pitch.round() as i32;
                add(
                    match m.kind {
                        crate::paragon::MarkKind::Gate => "gate",
                        crate::paragon::MarkKind::Glyph if m.glyph_matched => "glyph_match",
                        crate::paragon::MarkKind::Glyph => "glyph",
                        _ if m.active == Some(true) => "node_allocated",
                        _ if m.active.is_none() => "node_unknown",
                        _ => "node",
                    },
                    RectI {
                        x: x as i32 - d / 2,
                        y: y as i32 - d / 2,
                        w: d,
                        h: d,
                    },
                );
            }
        }
        if let Some(plan) = display.warplan {
            for m in &plan.marks {
                add(
                    "warplan",
                    RectI {
                        x: m.x - m.radius,
                        y: m.y - m.radius,
                        w: m.radius * 2,
                        h: m.radius * 2,
                    },
                );
            }
        }
        let history: Vec<_> = self
            .history
            .iter()
            .map(|s| {
                json!({
                    "frame_id":s.frame_id,"source_time_100ns":s.source_time_100ns,
                    "capture":s.capture,
                    "last_submission_id":s.last_submission,
                    "age_ms":now.saturating_duration_since(s.at).as_millis() as u64,
                    "observed":format!("{:?}",s.observed), "stable":format!("{:?}",s.stable),
                    "awaiting_game":s.awaiting_game, "authorized":format!("{:?}",s.authorized),
                    "mode":format!("{:?}",s.mode), "card_policy":format!("{:?}",s.policy), "card_task":s.task,
                    "panel_input":s.input, "pending":s.pending, "class":s.identity.class, "identity":s.identity,
                })
            })
            .collect();
        let capture = if cfg!(test) { "original_replay" } else { "WGC" };
        let mut meta = json!({"format":3, "capture":capture, "width":w, "height":h,
            "frame_id":latest.frame_id, "source_time_100ns":latest.source_time_100ns,
            "fresh":snapshot.fresh, "presentation":presentation,
            "submission_id":receipt.map(|s| s.id),
            "submission_frame_id":receipt.map(|s| s.frame_id),
            "decision":snapshot.decision.map(|(access, mode, task)| json!({
                "show":access.show, "authorized":format!("{:?}",access.page()),
                "mode":format!("{mode:?}"), "card_policy":format!("{:?}",access.card_policy()),
                "card_task":task, "card_present":snapshot.card_present,
                "craft_allowed":snapshot.craft_allowed,
            })),
            "identity":identity,
            "panel_scale_1440":h as f32/1440., "class_option_similarity_percent":scores,
            "class_options":feedback.mechanic_marks.marks.map(|m| m.map(|m| {
                let r = mapped(anchor, m.rect);
                json!({"selected":m.selected, "similarity_percent":m.confidence, "xywh":[r.x,r.y,r.w,r.h]})
            })),
            "expertise_badge_visible":display.expertise.map(|view| view.badge_visible),
            "mercenary":feedback.mercenary.map(|view| view.report()),
            "warplan":display.warplan.map(|v| json!({
                "branch":v.branch, "level":v.level, "available":v.available, "located":v.located,
                "nodes":v.marks.iter().map(|m| json!({
                    "id":m.id, "center":[m.x,m.y], "target":m.target,
                    "current":m.current, "locked":m.locked
                })).collect::<Vec<_>>()
            })),
            "skill_investment":feedback.investment.map(|v| json!({"node":v.id, "displayed":v.displayed, "spent":v.spent})),
            "skill_rim_quality":rim_scores,"layer_drawn":drawn.is_some(),
            "ui_scale_1152":h as f32 / 1152., "history":history, "boxes_xywh":boxes,
            "card_status":display.feedback.cards.map(|c| format!("{c:?}")),
            "card_expansion":feedback.expands_right().map(|right| if right { "right" } else { "left" }),
            "body_rails":feedback.body_edges.map(|e| json!({
                "left":e.left, "right":e.right, "left_top":e.left_top, "right_top":e.right_top
            })),
            "skill_drawer_evidence": display.skill_drawer.map(|d| json!({
                "header_seen": d.header_seen, "legend_seen": d.legend_seen
            })),
            "skill_tree_scale":display.pose.locked.then_some(display.pose.scale)});
        let path = home.join(diagnostics_settings::SNAPSHOTS);
        let gpu = latest.gpu;
        // F7 writes and annotates a private copy. Never modify the shared client.
        let mut pixels = frame.pixels.to_vec();
        crate::telemetry::bytes("snapshot_report_copy", pixels.len());
        let stamp = diagnostics_settings::unix_ms();
        self.worker = std::thread::Builder::new().name("scene-report".into()).spawn(move || {
            fs::create_dir_all(&path)?;
            let name = format!("report-{stamp}-{}",std::process::id());
            let dir = path.join(format!(".{name}.partial"));
            fs::create_dir(&dir)?;
            let result = (|| {
                if let Some(mut c) = ClassFrame::new(&pixels, w, h) {
                    // The gear-column conflict check must use the same HUD
                    // evidence as the scene router on this capture.
                    c.gpu = gpu;
                    meta["xbox_prompts"] = json!(c.prompts());
                    meta["bag_icon_confidence"] = json!(c.bag_scores());
                    meta["bag_shift_1440"] = json!(c.bag().map(|tabs| tabs.shift));
                    meta["bag_selected"] = json!(c.bag().and_then(|tabs| tabs.selected));
                    let emblem = c.emblem_reading();
                    meta["class_emblem"] = json!(emblem.as_ref().and_then(|e| e.accepted()
                        .map(|class| json!({"class":class.id(),"correlation":e.correlation}))));
                    meta["class_emblem_match"] = json!(emblem);
                    meta["class_weapon_layout"] = json!(c.equipment_class());
                    meta["evidence"] = json!({"bag":c.equipment_visible(),"stash":c.stash_visible(),
                        "gear_column":c.gear_column_visible(),"socketables":c.socketables_visible(),
                        "activity":c.activity_panel_visible(),"hud_center_1152":gpu.and_then(|g|g.hud),
                        "action_bar_pixels":gpu.and_then(|g|g.bar_pose),
                        "whispers_pixels":gpu.and_then(|g|g.whispers),
                        "hud_textures":gpu.map(|g| {
                            let [life,bar,resource,minimap] = g.hud_scores;
                            json!({"life":life,"action_bar":bar,"resource":resource,"minimap":minimap})
                        }),
                        "character_panel":c.character_panel_visible()});
                }
                meta["skill_icon_confidence"] = json!(crate::skill_progress::identity::scores(&pixels,w,h,gpu.and_then(|g|g.bar_pose)));
                for p in pixels.chunks_exact_mut(4) { p.swap(0,2); p[3] = 255; }
                let save = |name: &str, data: &[u8]| image::save_buffer(dir.join(name), data, w as u32, h as u32,
                    image::ColorType::Rgba8).map_err(io::Error::other);
                save("game.png", &pixels)?;
                for (kind, [x,y,bw,bh]) in boxes {
                    let color = if kind == "affix" { [255,206,45,255] } else { [25,245,240,255] };
                    let right = x.saturating_add(bw).min(w as i32);
                    let bottom = y.saturating_add(bh).min(h as i32);
                    let left = x.max(0);
                    let top = y.max(0);
                    if left >= right || top >= bottom { continue; }
                    let mut dot = |x:i32,y:i32| {
                        let i = 4*(x as usize + w*y as usize);
                        pixels[i..i+4].copy_from_slice(&color);
                    };
                    for x in left..right { dot(x, top); dot(x, bottom-1); }
                    for y in top..bottom { dot(left, y); dot(right-1, y); }
                }
                save("locations.png", &pixels)?;
                fs::write(dir.join("scene.json"), serde_json::to_vec_pretty(&meta)?)?;
                fs::rename(&dir, path.join(name))
            })();
            if result.is_err() {
                for name in ["game.png", "locations.png", "scene.json"] { let _ = fs::remove_file(dir.join(name)); }
                let _ = fs::remove_dir(dir);
            }
            result
        }).ok();
        if self.worker.is_none() {
            self.notify("无法启动诊断保存任务");
        }
    }
}

impl Drop for Reporter {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[test]
fn hidden_diagnostic_results_go_to_the_tray_once() {
    let mut report = Reporter::default();
    report.notify("saved");
    let mut sent = Vec::new();
    assert_eq!(report.poll(Instant::now(), false, |s| sent.push(s)), None);
    assert_eq!(report.poll(Instant::now(), false, |s| sent.push(s)), None);
    assert_eq!(report.poll(Instant::now(), true, |s| sent.push(s)), None);
    report.notify("shown");
    assert_eq!(report.poll(Instant::now(), true, |s| sent.push(s)), Some("shown"));
    report.submitted();
    report.poll(Instant::now(), false, |s| sent.push(s));
    report.notify("failed draw");
    assert_eq!(report.poll(Instant::now(), true, |s| sent.push(s)), Some("failed draw"));
    report.poll(Instant::now(), false, |s| sent.push(s));
    assert_eq!(sent, ["saved", "failed draw"]);
}

#[test]
fn only_current_receipts_supply_drawn_geometry() {
    let receipt = Some(Submission { frame_id: 12, id: 8 });
    assert_eq!(presentation_state(12, receipt, true, false), ("submitted", true));
    assert_eq!(presentation_state(12, receipt, false, false), ("reused", true));
    assert_eq!(presentation_state(13, receipt, false, false), ("retained", false));
    assert_eq!(presentation_state(13, None, false, false), ("none", false));
    assert_eq!(presentation_state(12, receipt, true, true), ("retrying", false));
}

#[test]
fn recent_decisions_distinguish_a_retained_scene_from_an_authorized_page() {
    let mut report = Reporter::default();
    let identity = crate::character_class::ClassTracker::default().status();
    let mut tracker = crate::scene::SceneTracker::default();
    tracker.observe(Scene::Disconnected);
    for _ in 0..13 {
        tracker.observe(Scene::Unknown);
        let access = FrameAccess::new(&tracker, true, false);
        report.observe(
            &tracker,
            identity,
            Instant::now(),
            access,
            WorkMode::Idle,
            "skip",
            None,
            None,
        );
    }
    assert_eq!(report.history.len(), 12);
    assert_eq!(report.history.front().unwrap().frame_id, 2);
    assert_eq!(report.history.back().unwrap().frame_id, 13);
    assert!(report.history.iter().all(|s| s.last_submission.is_none()));
    assert!(report.history.iter().all(|s| s.awaiting_game
        && s.stable == Scene::Unknown
        && s.authorized == Scene::Idle
        && s.policy == CardPolicy::Skip
        && s.task == "skip"));
    report.reset();
    assert!(report.history.is_empty());
    assert!(report.last.is_none());
}

#[test]
fn report_is_opt_in_bounded_and_keeps_the_original_separate() {
    let dir = std::env::temp_dir().join(format!(
        "hud-report-{}-{}",
        std::process::id(),
        diagnostics_settings::unix_ms()
    ));
    let mut report = Reporter::default();
    let identity = crate::character_class::ClassTracker::default().status();
    let now = Instant::now();
    let tracker = crate::scene::SceneTracker::default();
    for _ in 0..20 {
        report.observe(
            &tracker,
            identity,
            now,
            FrameAccess::new(&tracker, false, false),
            WorkMode::Idle,
            "skip",
            None,
            None,
        );
    }
    assert!(!dir.exists());
    let mut display = Display::default();
    display.feedback.bounds[0] = Some(RectI {
        x: -1,
        y: 1,
        w: 5,
        h: 7,
    });
    let pixels = [1, 2, 3, 0].repeat(320 * 240);
    report.request(
        &dir,
        &Frame {
            width: 320,
            height: 240,
            pixels: &pixels,
        },
        &display,
        now,
        identity,
        Snapshot::default(),
        None,
    );
    drop(report);
    let root = dir.join(diagnostics_settings::SNAPSHOTS);
    let folder = fs::read_dir(&root).unwrap().next().unwrap().unwrap().path();
    let data: serde_json::Value =
        serde_json::from_slice(&fs::read(folder.join("scene.json")).unwrap()).unwrap();
    assert_eq!(data["history"].as_array().unwrap().len(), 12);
    assert_eq!(data["identity"]["state"], "unknown");
    assert_eq!(data["history"][11]["identity"], data["identity"]);
    assert!(data["history"][11]["class"].is_null());
    for (file, color) in [
        ("game.png", [3, 2, 1, 255]),
        ("locations.png", [25, 245, 240, 255]),
    ] {
        assert_eq!(
            image::open(folder.join(file))
                .unwrap()
                .to_rgba8()
                .get_pixel(0, 1)
                .0,
            color
        );
        fs::remove_file(folder.join(file)).unwrap();
    }
    fs::remove_file(folder.join("scene.json")).unwrap();
    for d in [folder, root, dir] {
        fs::remove_dir(d).unwrap();
    }
}
