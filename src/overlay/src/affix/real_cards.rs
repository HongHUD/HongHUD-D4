//! Diagnostics on verified originals. Row measurement is guide-independent.
use super::*;

impl AffixScanner {
    // One original. Read the observed bounds synchronously, without
    // advancing the capture clock, the stability vote or the retry budget.
    pub(crate) fn inspect_cards(
        &mut self,
        ocr: &mut OcrWorker,
        frame: &crate::paragon::Frame<'_>,
        build: &BuildData,
        variant: usize,
        focus: EquipmentFocus,
        input: crate::scene::PanelInput,
        (x, y): (i32, i32),
    ) -> Option<slot_selection::SlotChoice> {
        self.clear();
        self.focus = focus;
        self.set_inventory_y(y);
        let size = (frame.width, frame.height);
        self.bag_hover.cell = rune_item::bag_cells(size, x, Some(y)).next();
        let plan = &build.variants[variant];
        self.read_original(ocr, frame, &plan.gear_affixes, x);
        // No Alt trace. Check default selection with actual worn-slot evidence.
        self.select_live_slot(plan, &build.class_name, frame, input, false).1
    }

    pub(crate) fn read_original(
        &mut self,
        ocr: &mut OcrWorker,
        frame: &crate::paragon::Frame<'_>,
        targets: &[GearAffixes],
        cursor_x: i32,
    ) {
        let size = (frame.width, frame.height);
        self.observe_frame(frame.pixels, size, true, cursor_x, Instant::now(), false);
        for (card, crop) in self.card_bounds().into_iter().enumerate() {
            let Some(crop) = crop else { continue };
            let mut job = ScanJob {
                card,
                generation: self.cards[card].generation,
                crop,
                height: frame.height,
                pixels: Vec::with_capacity((crop.w * crop.h * 4) as usize),
                targets: targets.to_vec(),
                vocabulary: self.vocabulary.clone(),
                core: self.core.clone(),
                timing: None,
            };
            for y in crop.y..crop.y + crop.h {
                let i = 4 * (y as usize * frame.width + crop.x as usize);
                job.pixels
                    .extend_from_slice(&frame.pixels[i..i + 4 * crop.w as usize]);
            }
            let response = ocr.read_crop(crop, frame.height, &job.pixels, true).unwrap();
            self.cards[card].apply_scan(finish_scan(&job, response), frame.pixels, size, Instant::now());
        }
    }
}

// Optional product comparison on the very same OCR response as the row
// diagnostics. This does not infer a cursor, Alt state, or an active hand.
struct Guide {
    build: BuildData,
    variant: usize,
    vocabulary: Arc<AffixVocabulary>,
}

impl Guide {
    fn selected() -> Option<&'static Self> {
        static GUIDE: OnceLock<Option<Guide>> = OnceLock::new();
        GUIDE.get_or_init(|| {
            let path = std::env::var_os("D4_REAL_AFFIX_GUIDE")?;
            let selection: crate::desktop_session::Selection =
                serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            let variant = selection.variant;
            let build = selection.build.with_item_power();
            build.validate_selection(variant).unwrap();
            let mut scanner = AffixScanner::new(Path::new("../../data"), false);
            scanner.apply_selection(&build, variant, build.core_affixes.clone(), true);
            Some(Self { build, variant, vocabulary: scanner.vocabulary })
        }).as_ref()
    }

    fn inspect(&self, job: &mut ScanJob, response: &OcrResponse, focus: &mut Vec<AffixView>) -> serde_json::Value {
        let variant = &self.build.variants[self.variant];
        job.vocabulary = self.vocabulary.clone();
        job.targets = variant.gear_affixes.clone();
        job.core = self.build.core_affixes.clone();
        let raw = OcrResponse { lines: response.lines.clone(), timing: None };
        let Some(result) = finish_scan(job, Some(raw)).unwrap() else {
            return serde_json::Value::Null;
        };
        let rect = |r: RectI| [r.x, r.y, r.w, r.h];
        let views = result.views.iter().map(|v| {
            let stats = v.stats.iter().map(|(row, name, core)| {
                (name, core, rect(v.rows[*row]))
            }).collect::<Vec<_>>();
            let sockets = v.sockets.marks.iter().map(|(r, _)| rect(*r)).collect::<Vec<_>>();
            assert_eq!(v.stats.len(), v.traits.stat_targets.len());
            let gutters = v.traits.gutters.iter().map(|&r| {
                assert!(result.stamp.regions.iter().any(|(b, s)| *b == r && !s.0.is_empty()));
                rect(r)
            }).collect::<Vec<_>>();
            let pair = focus.iter().find(|other| other.target_index == v.target_index).map(|other| {
                let mut changes = Vec::new();
                other.append_comparison(v, &mut changes);
                let links = (0..other.stats.len()).filter_map(|a| {
                    let b = other.paired_stat(a, v)?;
                    assert_eq!(other.traits.stat_targets[a], v.traits.stat_targets[b]);
                    Some([a, b])
                }).collect::<Vec<_>>();
                serde_json::json!({"changes":changes, "links":links})
            });
            serde_json::json!({
                "pair": pair, "slot": v.slot, "complete": v.complete, "power": v.item_power(),
                "target_index": v.target_index, "stat_targets": v.traits.stat_targets, "trait_stamps": gutters,
                "stats": stats, "missing": v.missing, "traits": v.trait_lines(&self.build, variant),
                "sockets": v.sockets.group("本件"), "socket_marks": sockets, "runes": v.sockets.runes,
                "socket_stamps": v.sockets.stamped_bounds(&result.stamp),
            })
        }).collect::<Vec<_>>();
        if job.card == 0 { *focus = result.views; }
        serde_json::json!({"views":views, "issue":result.issue.map(|e| format!("{e:?}"))})
    }
}

pub(crate) fn measure(
    ocr: &mut OcrWorker,
    pixels: &[u8],
    (width, height): (usize, usize),
    id: &str,
    expected: &[(i32, i32, bool)],
    markers: &[(i32, i32, String)],
) -> Vec<serde_json::Value> {
    let mut results = Vec::new();
    let mut matched = vec![0; markers.len()];
    let mut seen = vec![0usize; expected.len()];
    // No cursor was recorded for older screenshots. Keep both candidates,
    // without claiming which card was equipped or under the cursor.
    let guide = Guide::selected();
    // For actual guide comparisons a pair needs a unique equipped banner.
    let mut focus = Vec::new();
    let mut locator = CardLocator::default();
    let cards = if guide.is_some() {
        locator.find_equipment(pixels, (width, height), -1)
    } else {
        locator.unordered(pixels, (width, height))
    };
    let Some(cards) = cards
    else {
        assert!(
            expected.is_empty() && markers.is_empty(),
            "{id}: annotated card not found"
        );
        return results;
    };
    for (side, crop) in [Some(cards.hovered), cards.equipped].into_iter().flatten().enumerate() {
        let mut job = tests::empty_job(height);
        job.card = side;
        job.crop = crop;
        for y in crop.y..crop.y + crop.h {
            let i = (y as usize * width + crop.x as usize) * 4;
            job.pixels
                .extend_from_slice(&pixels[i..i + 4 * crop.w as usize]);
        }
        let trace = std::env::var_os("D4_REAL_OCR_TRACE").is_some();
        let read_start = Instant::now();
        let mut response = ocr.read_crop_with_trace(crop, height, &job.pixels, true, trace).unwrap();
        let read_us = read_start.elapsed().as_micros();
        let timing = response.as_mut().and_then(|r| r.timing.take());
        let match_start = Instant::now();
        let applied = guide.zip(response.as_ref()).map(|(g, r)| g.inspect(&mut job, r, &mut focus));
        let match_us = applied.as_ref().map(|_| match_start.elapsed().as_micros());
        let lines = scan_lines(&job, response).unwrap_or_default();
        let left = lines
            .iter()
            .find(|line| {
                let text = letters(&line.text);
                (text.contains("物品强度") || text.contains("物品度")) && line.number_x.is_some()
            })
            .map(|line| line.rect.x);
        let rect = |r: RectI| [r.x, r.y, r.w, r.h];
        let rows = lines
            .iter()
            .filter_map(|line| {
                let x = left?;
                let now = Instant::now();
                let hit = attribute_bullet::locate(&job, x, line.rect);
                let us = now.elapsed().as_micros();
                for (i, &(x, y, ordinary)) in expected.iter().enumerate() {
                    let r = line.rect;
                    if (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y) {
                        assert_eq!(
                            hit.is_some(),
                            ordinary,
                            "{id}: unexpected bullet at text ({x},{y})"
                        );
                        seen[i] += 1;
                    }
                }
                let start = Instant::now();
                let badge = traits::probe(&job, x, line);
                let socket = gems::probe(&job, x, line);
                let special_us = start.elapsed().as_micros();
                for (i, (x, y, kind)) in markers.iter().enumerate() {
                    let r = line.rect;
                    if (r.x..r.x + r.w).contains(x) && (r.y..r.y + r.h).contains(y) {
                        assert!(
                            !(badge.is_some() && socket.is_some()),
                            "{id}: conflicting markers"
                        );
                        let detected = badge
                            .as_ref()
                            .or(socket.as_ref())
                            .map_or("None", |v| v.0.as_str());
                        // Optional name/value are independently read annotations,
                        // not OCR inputs. Verify the same roll used by the HUD.
                        let mut fields = kind.split(':');
                        assert_eq!(detected, fields.next().unwrap(), "{id}: marker at text ({x},{y})");
                        if let Some(name) = fields.next() {
                            if matches!(detected, "Ruby" | "Skull" | "Emerald") {
                                assert_eq!(line.text, name, "{id}: socket effect at ({x},{y})");
                            } else {
                                let value = fields.next().expect("missing tempered value");
                                traits::check_temper(&job, left.unwrap(), line, name, value);
                            }
                            assert!(fields.next().is_none());
                        }
                        matched[i] += 1;
                    }
                }
                Some(serde_json::json!({
                    "badge":badge,"socket":socket,"special_us":special_us,
                    "text":line.text, "socket_text":socket.as_ref().map(|_| &line.text),
                    "rect":rect(line.rect), "ordinary":hit.is_some(), "hit":hit, "us":us
                }))
            })
            .collect::<Vec<_>>();
        let mut result = serde_json::json!({"bounds":rect(crop),"left":left,"rows":rows,
            "read_us":read_us, "comparison_us":match_us});
        if let Some(applied) = applied {
            result["applied"] = applied;
        }
        if let Some(timing) = timing {
            result["ocr_trace"] = timing;
        }
        results.push(result);
    }
    // A missing or overlapping OCR row must not pass as a negative sample.
    for (n, label) in matched.into_iter().zip(markers) {
        assert_eq!(n, 1, "{id}: expected just one marker row for {label:?}");
    }
    for (n, label) in seen.into_iter().zip(expected) {
        assert_eq!(n, 1, "{id}: expected just one OCR row for {label:?}");
    }
    results
}
