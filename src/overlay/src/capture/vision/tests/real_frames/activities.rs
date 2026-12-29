//! Independent readings and, only with recorded contiguous WGC metadata,
//! page authorization. The latter has no inferred mouse or click events.
use super::sequence::Recording;
use crate::{
    capture::Evidence,
    character_class::ClassFrame,
    desktop_session::Selection,
    mercenary_panel,
    overlay::activities_replay::Canvas,
    paragon::Frame,
    runtime::{
        schedule::{BranchChange, FrameAccess},
        Display, Page, Plans, Publication, WorkMode,
    },
    scene::{Scene, SceneTracker},
};
use serde_json::{json, Value};
use std::{fs, io::Write, path::PathBuf, time::Instant};

// A full game screenshot may have no independently measured window client.
// Keep this observation out of client-size and timing acceptance.
#[test]
#[ignore = "requires a verified original activity screenshot and a real selection"]
fn screenshot() {
    let (pixels, size) = super::load(&std::env::var("D4_REAL_ACTIVITY_SCREENSHOT").unwrap());
    let mut gpu = super::Hardware::new();
    let src = gpu.upload(&pixels, size);
    let mut evidence = gpu.run(&src, size);
    evidence.refine(&pixels, size);
    let scene = super::classify(&pixels, size, evidence);
    let frame = Frame {
        pixels: &pixels,
        width: size.0,
        height: size.1,
    };
    let observation = Replay::load()
        .unwrap()
        .inspect("screenshot", &frame, scene, evidence, None);
    let mut output = fs::File::create_new(std::env::var_os("D4_REAL_RESULTS").unwrap()).unwrap();
    writeln!(
        output,
        "{}",
        json!({"image_size":size,"client":null,"scene":format!("{scene:?}"),"activity":observation})
    )
    .unwrap();
    assert!(
        matches!(scene, Scene::Warplan | Scene::Mercenary),
        "unrecognized activity screenshot: {scene:?}"
    );
}

struct Guide {
    selection: Selection,
    plans: Plans,
    page: Page,
}

pub(super) struct Replay {
    guides: Vec<Guide>,
    ink: bool,
    canvas: Option<Canvas>,
}

impl Replay {
    pub(super) fn load() -> Option<Self> {
        let path = PathBuf::from(std::env::var_os("D4_REAL_ACTIVITY_GUIDE")?);
        let mut paths = if path.is_dir() {
            fs::read_dir(path)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
                .collect::<Vec<_>>()
        } else {
            vec![path]
        };
        paths.sort();
        assert!(!paths.is_empty(), "no activity guide selections");
        let guides = paths
            .into_iter()
            .map(|path| {
                let selection: Selection =
                    serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
                selection
                    .build
                    .validate_selection(selection.variant)
                    .unwrap();
                let plans = Plans::new(&selection.build, selection.variant);
                Guide {
                    selection,
                    plans,
                    page: Page::default(),
                }
            })
            .collect();
        Some(Self {
            guides,
            ink: std::env::var_os("D4_REAL_ACTIVITY_INK").is_some(),
            canvas: None,
        })
    }

    pub(super) fn inspect(
        &mut self,
        id: &str,
        frame: &Frame<'_>,
        scene: Scene,
        gpu: Evidence,
        sequence: Option<&Recording>,
    ) -> Value {
        let (observed, panel) = match scene {
            Scene::Warplan => (WorkMode::Warplan, "warplan"),
            Scene::Mercenary => (
                WorkMode::Mercenary,
                mercenary_panel::replay_panel(frame).expect("classified mercenary page"),
            ),
            _ if sequence.is_some() => (WorkMode::Idle, "other"),
            _ => return Value::Null,
        };
        let mut tracker = SceneTracker::default();
        if sequence.is_none() {
            let mut class = ClassFrame::new(frame.pixels, frame.width, frame.height).unwrap();
            class.gpu = Some(gpu);
            tracker.observe_frame(scene, Some(class));
            assert!(
                tracker.needs_confirmation(),
                "{id}: isolated capture authorized a page"
            );
        }
        let game_class = sequence.and_then(|s| s.class_access().1);
        let mut rows = Vec::new();
        for Guide {
            selection,
            plans,
            page,
        } in &mut self.guides
        {
            let build = &selection.build;
            let index = selection.variant;
            let original = build.variants[index].source.as_ref();
            // A still exercises the full reader for the detected scene and
            // checks that the cold publication gate stays shut. On a recording
            // read only what the real tracker and the current guide authorize.
            let enabled = plans.has_targets && selection.visible != Some(false);
            let (access, mode) = if let Some(recording) = sequence {
                let (access, granted) = recording.guide_access(&build.class_name);
                (
                    access,
                    if enabled && granted == observed {
                        observed
                    } else {
                        WorkMode::Idle
                    },
                )
            } else {
                (FrameAccess::new(&tracker, enabled, false), observed)
            };
            if sequence.is_none() || page.mode != mode {
                *page = Page {
                    mode,
                    ..Default::default()
                };
            }
            let read_us = (mode != WorkMode::Idle).then(|| {
                let start = Instant::now();
                page.read_panel(
                    frame,
                    build,
                    index,
                    plans,
                    game_class,
                    scene,
                    Some(gpu),
                    &mut BranchChange::default(),
                );
                start.elapsed().as_micros()
            });
            let publication =
                Publication::compose(page, plans, access, None, page.panels, [None; 2]);
            if sequence.is_none() || mode == WorkMode::Idle {
                assert!(
                    !publication.guidance
                        && publication.content.warplan.is_none()
                        && publication.content.feedback.mercenary.is_none(),
                    "{id}: inactive page leaked into publication"
                );
            }
            let content = if sequence.is_some() {
                publication.content
            } else {
                Display {
                    warplan: page.warplan_view.as_ref(),
                    feedback: page.panels,
                    plans: Some(plans),
                    ..Default::default()
                }
            };
            let paint = self.ink.then(|| {
                self.canvas
                    .get_or_insert_with(|| Canvas::new(frame, selection))
                    .inspect(frame, selection, &content)
            });
            let mut row = json!({
                "guide":{"channel":build.source.as_ref().map(|s|&s.channel),"id":build.bd,
                    "revision":build.source.as_ref().map(|s|&s.revision),"variant":index},
                "page":format!("{:?}",access.page()),"guidance":publication.guidance,
                "read_us":read_us,"paint":paint,
            });
            if let Some(view) = content.warplan {
                let branch = view.branch.as_deref();
                let raw = original
                    .and_then(|v| v.fields.get("warplan"))
                    .and_then(|v| v.get(branch?));
                let targets = branch
                    .and_then(|key| build.warplan_branch(key))
                    .and_then(|b| build.variants[index].warplan_targets(b));
                assert_eq!(view.has_targets, targets.is_some(), "{id}: invalid branch");
                for m in &view.marks {
                    assert_eq!(
                        targets.as_ref().and_then(|t| t.get(&m.id)),
                        Some(&m.target),
                        "{id}: wrong activity goal"
                    );
                }
                row["raw"] = json!(raw);
                row["view"] = json!(view);
                row["state"] = json!(view.state());
            } else if mode == WorkMode::Mercenary {
                let raw = original.and_then(|v| v.fields.get("mercenary"));
                row["raw"] = json!(raw);
                row["view"] = json!(page.panels.mercenary);
                row["marks"] = json!(page.panels.mercenary.map(|v| v.marks()));
                row["goals"] = json!(plans
                    .mercenary
                    .as_ref()
                    .map(|plan| (&plan.primary, &plan.selected)));
            }
            rows.push(row);
        }
        json!({"panel":panel,"recorded":sequence.is_some(),"readings":rows})
    }
}
