//! Reuse the same OCR response for the historical title report and the
//! optional guide comparison. Never use a test label to select a vendor.
use super::*;
use crate::native_ocr::OcrWorker;
use serde_json::{json, Value};

pub(crate) struct Reading {
    lines: Vec<OcrLine>,
    panel: Option<Panel>,
    elapsed_us: u128,
}

impl Reading {
    pub(crate) fn new(f: &Frame<'_>, worker: &mut OcrWorker) -> Option<Self> {
        let kind = sheet(f)?;
        let roi = region(f)?;
        let start = Instant::now();
        let lines = worker
            .read_cancellable(
                roi,
                f.height,
                &panel_text::copy(f, roi),
                false,
                false,
                &|| false,
            )
            .unwrap()?
            .lines;
        let elapsed_us = start.elapsed().as_micros();
        let panel = Panel::confirmed(kind, &lines, f.height);
        Some(Self {
            lines,
            panel,
            elapsed_us,
        })
    }

    pub(crate) fn labels(&self, height: usize) -> Value {
        let titles = self
            .lines
            .iter()
            .filter(|l| l.y * 1200 < 205 * height as i32)
            .map(|l| &l.text)
            .collect::<Vec<_>>();
        json!({"panel":self.panel.map(|p| format!("{p:?}")), "titles":titles})
    }

    pub(crate) fn inspect(&self, f: &Frame<'_>, plan: &Plan) -> (Option<View>, Value) {
        let start = Instant::now();
        let candidate = self
            .panel
            .and_then(|panel| plan.read_panel(f, &self.lines, panel));
        let match_us = start.elapsed().as_micros();
        let conflicting_rows = candidate.as_ref().is_some_and(|c| c.conflicting_rows);
        let card_check_us = candidate.as_ref().and_then(|c| c.card_check_us);
        let card = candidate
            .as_ref()
            .and_then(|c| c.card)
            .map(|r| [r.x, r.y, r.w, r.h]);
        let view = candidate.and_then(Candidate::verified);
        let gear = self
            .panel
            .filter(|p| *p != Panel::Recipes && card.is_none() && !conflicting_rows)
            .and_then(|_| plan.single_gear(&self.lines, f.height));
        let enchant = self
            .panel
            .filter(|p| *p == Panel::Enchant)
            .and_then(|_| EnchantRows::read(f, &self.lines))
            .map(|range| {
                let (stage, top, bottom) = match range {
                    EnchantRows::Current { top, bottom } => ("current", top, bottom),
                    EnchantRows::Choices { top, bottom } => ("choices", top, bottom),
                };
                json!({"stage":stage, "top":top, "bottom":bottom})
            });
        let targets = gear.map(targets);
        // Body OCR stays local and opt-in. Line coordinates are in the
        // original client. A test can inspect them even when painting is vetoed.
        let rows = std::env::var_os("D4_REAL_CRAFT_ROWS").map(|_| {
            self.lines
                .iter()
                .map(|line| {
                    json!({
                        "xywh":[line.x,line.y,line.w,line.h], "text":line.text
                    })
                })
                .collect::<Vec<_>>()
        });
        let marks = view
            .into_iter()
            .flat_map(|v| v.marks)
            .flatten()
            .map(|m| {
                let r = m.rect;
                let label = self
                    .lines
                    .iter()
                    .find(|l| (l.x, l.y, l.w, l.h) == (r.x, r.y, r.w, r.h))
                    .map(|line| label_name(&line.text));
                json!({"xywh":[r.x,r.y,r.w,r.h], "ink":format!("{:?}",m.ink), "label":label})
            })
            .collect::<Vec<_>>();
        (
            view,
            json!({
                "targets":targets,"marks":marks,"enchant":enchant,
                "conflicting_rows":conflicting_rows,"blocking_card":card,"card_check_us":card_check_us,
                "ocr_us":self.elapsed_us,"match_us":match_us,"rows":rows
            }),
        )
    }
}

fn targets(item: &Gear) -> Value {
    let master = item.master.as_ref().map(|target| {
        json!({
            "key":target.key, "label":target.label, "unique":target.label_unique,
            "by_label":target.matches_label(&target.label)
        })
    });
    json!({"slot":item.slot,"enchant":item.ordinary,"master":master,"recipes":item.recipes})
}

/// Verify imported choices without relying on legacy crafting cutouts.
#[test]
#[ignore = "requires original D4_IMPORT_EXPORT selections and a new D4_REAL_CRAFT_PLANS output"]
fn exported_targets() {
    use std::{fs, io::Write};
    let mut files = fs::read_dir(std::env::var_os("D4_IMPORT_EXPORT").unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect::<Vec<_>>();
    files.sort();
    assert!(!files.is_empty(), "no exported selections");
    let mut output =
        fs::File::create_new(std::env::var_os("D4_REAL_CRAFT_PLANS").unwrap()).unwrap();
    for path in files {
        let selected: crate::desktop_session::Selection =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let index = selected.variant;
        selected.build.validate_selection(index).unwrap();
        let build = selected.build.with_item_power();
        let plan = Plan::new(&build, &build.variants[index]);
        let gear = plan.gear.iter().map(targets).collect::<Vec<_>>();
        let source = build.source.as_ref();
        writeln!(
            output,
            "{}",
            json!({
                "channel":source.map(|s|&s.channel), "id":build.bd,
                "revision":source.map(|s|&s.revision), "variant":index, "gear":gear
            })
        )
        .unwrap();
    }
}
