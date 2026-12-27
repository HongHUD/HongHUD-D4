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
        (x, y): (i32, i32),
    ) {
        self.clear();
        self.focus = focus;
        self.set_inventory_y(y);
        let size = (frame.width, frame.height);
        self.bag_hover.cell = rune_item::bag_cells(size, x, Some(y)).next();
        let plan = &build.variants[variant];
        self.read_original(ocr, frame, &plan.gear_affixes, x);
        // No Alt trace. Check default selection with actual worn-slot evidence.
        self.select_live_slot(plan, &build.class_name, frame, false);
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
    let Some(cards) =
        CardLocator::default().find::<false>(pixels, (width, height), width as i32 / 2)
    else {
        assert!(
            expected.is_empty() && markers.is_empty(),
            "{id}: annotated card not found"
        );
        return results;
    };
    for crop in [Some(cards.hovered), cards.equipped].into_iter().flatten() {
        let mut job = tests::empty_job(height);
        job.crop = crop;
        for y in crop.y..crop.y + crop.h {
            let i = (y as usize * width + crop.x as usize) * 4;
            job.pixels
                .extend_from_slice(&pixels[i..i + 4 * crop.w as usize]);
        }
        let response = ocr.read_crop(crop, height, &job.pixels, true).unwrap();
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
                            if detected == "Ruby" {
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
                    "rect":rect(line.rect), "ordinary":hit.is_some(), "hit":hit, "us":us
                }))
            })
            .collect::<Vec<_>>();
        results.push(serde_json::json!({"bounds":rect(crop),"left":left,"rows":rows}));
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
