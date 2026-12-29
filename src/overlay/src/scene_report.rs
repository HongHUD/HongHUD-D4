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

#[derive(Clone, Copy)]
struct Sample {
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

#[derive(Default)]
pub(crate) struct Reporter {
    history: VecDeque<Sample>,
    worker: Option<JoinHandle<io::Result<()>>>,
    message: Option<(&'static str, Instant)>,
}

impl Reporter {
    pub fn reset(&mut self) {
        self.history.clear();
    }

    pub fn observe(
        &mut self,
        tracker: &crate::scene::SceneTracker,
        identity: ClassStatus,
        at: Instant,
        access: FrameAccess<'_>,
        mode: WorkMode,
        task: &'static str,
    ) {
        if self.history.len() == 12 {
            self.history.pop_front();
        }
        self.history.push_back(Sample {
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

    pub fn notify(&mut self, text: &'static str) {
        self.message = Some((text, Instant::now() + Duration::from_secs(3)));
    }

    pub fn poll(&mut self, now: Instant) -> Option<&'static str> {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            let saved = matches!(self.worker.take().unwrap().join(), Ok(Ok(())));
            self.notify(if saved {
                "诊断包已保存"
            } else {
                "诊断包保存失败，请检查可用空间和目录权限"
            });
        }
        self.message
            .filter(|(_, until)| now < *until)
            .map(|(text, _)| text)
    }

    pub fn request(
        &mut self,
        home: &Path,
        frame: &Frame<'_>,
        display: &Display<'_>,
        now: Instant,
        identity: ClassStatus,
        drawn: Option<&crate::overlay::Direct2DOverlay>,
        variant: Option<&crate::build_data::BuildVariant>,
    ) {
        if self.worker.is_some() {
            self.notify("诊断包正在保存");
            return;
        }
        let (w, h) = (frame.width, frame.height);
        if self.history.is_empty()
            || w == 0
            || h == 0
            || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(frame.pixels.len())
        {
            self.notify("没有可用的游戏画面");
            return;
        }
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
                if m.matched {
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
                    "age_ms":now.saturating_duration_since(s.at).as_millis() as u64,
                    "observed":format!("{:?}",s.observed), "stable":format!("{:?}",s.stable),
                    "awaiting_game":s.awaiting_game, "authorized":format!("{:?}",s.authorized),
                    "mode":format!("{:?}",s.mode), "card_policy":format!("{:?}",s.policy), "card_task":s.task,
                    "panel_input":s.input, "pending":s.pending, "class":s.identity.class, "identity":s.identity,
                })
            })
            .collect();
        let mut meta = json!({"format":2, "capture":"WGC", "width":w, "height":h,
            "identity":identity,
            "panel_scale_1440":h as f32/1440., "class_option_similarity_percent":scores,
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
        let gpu = self.history.back().and_then(|s| s.gpu);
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
        );
    }
    assert_eq!(report.history.len(), 12);
    assert!(report.history.iter().all(|s| s.awaiting_game
        && s.stable == Scene::Unknown
        && s.authorized == Scene::Idle
        && s.policy == CardPolicy::Skip
        && s.task == "skip"));
    report.reset();
    assert!(report.history.is_empty());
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
        None,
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
