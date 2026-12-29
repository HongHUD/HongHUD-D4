//! A blue rank includes equipment. Only the title, rank and contribution of
//! one intact tooltip can establish the actual points spent on that skill.
use crate::{affix::OcrLine, build_data::BuildVariant, matcher::RectI, panel_text, paragon::Frame};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Investment {
    pub id: u32,
    pub displayed: u32,
    pub spent: u32,
    pub rect: RectI,
}

struct Tooltip {
    name: String,
    displayed: u32,
    limit: u32,
    spent: u32,
}

fn rank(text: &str) -> Option<u32> {
    if text.len() > 3
        || text.len() > 1 && text.starts_with('0')
        || !text.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    text.parse().ok()
}
impl Tooltip {
    fn read(lines: &[OcrLine], rect: RectI) -> Option<Self> {
        let [a, b, c] = lines else {
            return None;
        };
        let mut rows = [a, b, c];
        rows.sort_by_key(|l| l.y);
        for (line, expected) in rows.iter().zip([43, 100, 142]) {
            if line.x < 0
                || line.y < 0
                || line.w < 1
                || line.h < 1
                || line.x.checked_add(line.w)? > rect.w
                || line.y.checked_add(line.h)? > rect.h
                || ((line.x + line.w / 2) - rect.w / 2).abs() * 412 > rect.w * 16
                || ((line.y + line.h / 2) * 164 - expected * rect.h).abs() > rect.h * 9
            {
                return None;
            }
        }
        let clean = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let name = clean(&rows[0].text);
        let label = clean(&rows[1].text);
        let (total, limit) = label.strip_prefix("级别")?.split_once('/')?;
        let (displayed, limit) = (rank(total)?, rank(limit)?);
        let value = clean(&rows[2].text)
            .replace('（', "(")
            .replace('）', ")")
            .replace('：', ":");
        let bonus = rank(value.strip_prefix("(物品贡献:")?.strip_suffix(')')?)?;
        let spent = displayed.checked_sub(bonus)?;
        (bonus > 0 && limit > 0 && spent <= limit && !name.is_empty()).then_some(Self {
            name,
            displayed,
            limit,
            spent,
        })
    }

    fn bind(&self, variant: &BuildVariant, rect: RectI) -> Option<Investment> {
        let plan = variant.skill_plan.as_ref()?;
        let mut candidates = variant
            .nodes
            .iter()
            .filter(|n| n.kind == "skill" && n.name == self.name);
        let node = candidates.next()?;
        if candidates.next().is_some() || node.max_ranks != self.limit || node.points == 0 {
            return None;
        }
        plan.reward(node)?;
        Some(Investment {
            id: node.id,
            displayed: self.displayed,
            spent: self.spent,
            rect,
        })
    }
}

fn blue(p: &[u8]) -> bool {
    p[0] > 110
        && p[0].saturating_sub(p[2]) > 58
        && p[0].saturating_sub(p[1]) > 46
        && p[1].abs_diff(p[2]) < 43
}

/// Find paired blue numbers straddling the horizontal rank strip. Coordinates
/// are relative to the number, so scrolling, docking and ultrawide layouts
/// don't move the search away from the tooltip. Never choose between two.
fn locate(f: &Frame<'_>) -> Option<RectI> {
    if !crate::ui_layout::valid(f) {
        return None;
    }
    let (w, h) = (f.width as i32, f.height as i32);
    let s = |n: i32| ((n as f32 * h as f32 / 1440.).round() as i32).max(1);
    let pixel = |x: i32, y: i32| &f.pixels[(y as usize * f.width + x as usize) * 4..];
    let step = s(4) as usize;
    let mut found: Option<RectI> = None;
    let mut attempts = 0;
    for y in (s(91)..h - s(53)).step_by(step) {
        for x in (s(221)..w - s(221)).step_by(step) {
            if !blue(pixel(x, y)) {
                continue;
            }
            if found.is_some_and(|r| {
                (r.x + r.w / 2 - x).abs() <= s(28) && (r.y + s(100) - y).abs() <= s(16)
            }) {
                continue;
            }
            let gray = |x, y| {
                let p = pixel(x, y);
                (40..108).contains(&p[1]) && p[1].abs_diff(p[2]) < 24 && p[1].abs_diff(p[0]) < 25
            };
            if !gray(x - s(115), y) && !gray(x + s(115), y) {
                continue;
            }
            if ![s(112), s(160), s(195)].into_iter().all(|off| {
                [x - off, x + off].into_iter().all(|u| {
                    (gray(u, y) || gray(u, y + s(4)))
                        && pixel(u, y - s(36))[1] < 50
                        && pixel(u, y + s(36))[1] < 50
                })
            }) {
                continue;
            }
            attempts += 1;
            if attempts > 96 {
                return None;
            }
            let bounds = |cx: i32, cy: i32, rx: i32, ry: i32| {
                let (mut left, mut right, mut top, mut bottom, mut count) = (w, 0, h, 0, 0);
                if cx < rx || cy < ry || cx + rx >= w || cy + ry >= h {
                    return None;
                }
                for v in cy - ry..=cy + ry {
                    for u in cx - rx..=cx + rx {
                        if blue(pixel(u, v)) {
                            left = left.min(u);
                            right = right.max(u);
                            top = top.min(v);
                            bottom = bottom.max(v);
                            count += 1;
                        }
                    }
                }
                (count >= s(5) * s(6)
                    && right - left >= s(4)
                    && right - left <= s(34)
                    && bottom - top >= s(11)
                    && bottom - top <= s(25))
                .then_some(((left + right) / 2, (top + bottom) / 2))
            };
            let Some((a, b)) = bounds(x, y, s(29), s(20)) else {
                continue;
            };
            let cx = a - s(6);
            let Some((u, v)) = bounds(cx + s(56), b + s(42), s(24), s(15)) else {
                continue;
            };
            if (u - cx - s(56)).abs() > s(10) || (v - b - s(42)).abs() > s(4) {
                continue;
            }
            let rect = RectI {
                x: cx - s(206),
                y: b - s(100),
                w: s(412),
                h: s(164),
            };
            if rect.x < 0 || rect.y < 0 || rect.x + rect.w > w || rect.y + rect.h > h {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(rect);
        }
    }
    found
}

struct Stamp {
    rect: RectI,
    size: (usize, usize),
    ink: Vec<u8>,
}
impl Stamp {
    fn new(f: &Frame<'_>, rect: RectI) -> Self {
        let mut ink = Vec::new();
        // Include all strokes, especially a single changed bonus digit. The
        // translucent background may animate while the actual text is fixed.
        let half = (rect.w * 3 / 10).max(1);
        for y in rect.y + rect.h / 12..rect.y + rect.h {
            let offset = (y as usize * f.width + (rect.x + rect.w / 2 - half) as usize) * 4;
            for p in f.pixels[offset..offset + half as usize * 8].chunks_exact(4) {
                // Rank digits are blue. A moving green light behind the
                // white name is not a white glyph. Keep intensity as well as
                // the threshold so a small brightness change is harmless.
                ink.push(if blue(p) { 255 } else { p[1].min(p[2]).min(254) });
            }
        }
        Self {
            rect,
            size: (f.width, f.height),
            ink,
        }
    }
    fn agrees(&self, other: &Self) -> bool {
        self.rect == other.rect
            && self.size == other.size
            && self
                .ink
                .iter()
                .zip(&other.ink)
                .filter(|&(&a, &b)| {
                    if a == 255 || b == 255 {
                        a != b
                    } else {
                        (a >= 129) != (b >= 129) && a.abs_diff(b) > 10
                    }
                })
                .take(4)
                .count()
                < 4
    }
}

#[derive(Default)]
pub(crate) struct Reader {
    text: panel_text::Reader,
    stamp: Option<Stamp>,
    checked: bool,
    due: Option<Instant>,
    value: Option<Investment>,
}
impl Reader {
    pub fn clear(&mut self) {
        if self.stamp.take().is_some() {
            self.text.clear();
        }
        self.checked = false;
        self.due = None;
        self.value = None;
    }
    pub fn update(
        &mut self,
        engine: &Arc<panel_text::Engine>,
        variant: Option<&BuildVariant>,
        f: &Frame<'_>,
        fresh: bool,
        now: Instant,
    ) -> Option<Investment> {
        let Some(variant) = variant.filter(|v| {
            v.skill_plan.is_some() && v.nodes.iter().any(|n| n.points > 0 && n.kind == "skill")
        }) else {
            self.clear();
            return None;
        };
        if fresh || !self.checked {
            let Some(rect) = locate(f) else {
                self.clear();
                self.checked = true;
                return None;
            };
            let stamp = Stamp::new(f, rect);
            if self.stamp.as_ref().is_none_or(|s| !s.agrees(&stamp)) {
                self.clear();
                self.stamp = Some(stamp);
                self.due = Some(now + Duration::from_millis(30));
            }
            self.checked = true;
        }
        let rect = self.stamp.as_ref()?.rect;
        if let Some(result) = self.text.poll() {
            self.value = result.and_then(|lines| Tooltip::read(&lines, rect)?.bind(variant, rect));
        }
        if self.due.is_some_and(|t| now >= t) && self.text.submit(engine, f, rect) {
            self.due = None;
        }
        self.value
    }
}

/// A single static detail card. Do not synthesize pointer events, timer
/// ticks or new frames to make the asynchronous reader fire in a replay.
#[cfg(test)]
pub(crate) fn inspect(
    worker: &mut crate::native_ocr::OcrWorker,
    f: &Frame<'_>,
    variant: Option<&BuildVariant>,
) -> (Option<Investment>, serde_json::Value) {
    let Some(rect) = locate(f) else {
        return (None, serde_json::json!({"located":false}));
    };
    let pixels = panel_text::copy(f, rect);
    let result = worker.read_crop(rect, f.height, &pixels, false).unwrap();
    let tip = result.and_then(|r| Tooltip::read(&r.lines, rect));
    let bound = tip.as_ref().and_then(|t| t.bind(variant?, rect));
    (bound, serde_json::json!({
        "located":true, "bounds":[rect.x,rect.y,rect.w,rect.h],
        "node":bound.map(|v| v.id), "displayed":tip.as_ref().map(|t| t.displayed),
        "spent":bound.map(|v| v.spent),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn image(name: &str) -> image::RgbaImage {
        let mut img = image::open(format!("../../test/fixtures/class/{name}.png"))
            .unwrap()
            .to_rgba8();
        for p in img.pixels_mut() {
            p.0.swap(0, 2);
        }
        img
    }
    fn frame(im: &image::RgbaImage) -> Frame<'_> {
        Frame {
            pixels: im.as_raw(),
            width: im.width() as usize,
            height: im.height() as usize,
        }
    }
    #[test]
    fn rank_stamp_ignores_teal_light_but_not_a_new_digit() {
        let rect = RectI { x: 0, y: 0, w: 80, h: 40 };
        let stamp = |pixel: [u8; 4]| {
            let pixels = pixel.repeat(80 * 40);
            Stamp::new(&Frame { width: 80, height: 40, pixels: &pixels }, rect)
        };
        let old = stamp([125, 125, 125, 255]);
        assert!(old.agrees(&stamp([132, 132, 132, 255])));
        assert!(old.agrees(&stamp([140, 166, 44, 255])));
        assert!(!old.agrees(&stamp([255, 100, 100, 255])));
        assert!(!old.agrees(&stamp([213, 213, 213, 255])));
    }
    #[test]
    fn only_one_intact_pair() {
        for name in [
            "warlock-claws",
            "eternal-warlock-tree",
            "eternal-assign",
            "seasonal-assign",
        ] {
            assert_eq!(locate(&frame(&image(name))), None, "{name}");
        }
        assert_eq!(
            locate(&Frame {
                pixels: &[],
                width: 1920,
                height: 1080
            }),
            None
        );
        let mut im = image("warlock-fortyone");
        let first = locate(&frame(&im)).unwrap();
        let before = Stamp::new(&frame(&im), first);
        let crop = image::imageops::crop_imm(&im, 1690, 125, 510, 169).to_image();
        image::imageops::replace(&mut im, &crop, 400, 125);
        assert_eq!(locate(&frame(&im)), None);
        let mut im = image("warlock-fortyone");
        for y in 257..283 {
            for x in 1985..2019 {
                im.put_pixel(x, y, image::Rgba([30; 4]));
            }
        }
        assert!(!before.agrees(&Stamp::new(&frame(&im), first)));
        assert_eq!(locate(&frame(&im)), None);
    }
    #[test]
    fn numbers_and_alignment_must_agree() {
        let rect = RectI {
            x: 0,
            y: 0,
            w: 412,
            h: 164,
        };
        let line = |s: &str, y| OcrLine {
            text: s.to_owned(),
            x: 146,
            y,
            w: 120,
            h: 26,
        };
        let read = |total: &str, bonus: &str| {
            Tooltip::read(&[line("技能", 30), line(total, 87), line(bonus, 129)], rect)
                .map(|v| v.spent)
        };
        assert_eq!(read("级别 41/15", "（物品贡献：26）"), Some(15));
        assert_eq!(read("级别6/15", "(物品贡献: 6)"), Some(0));
        for (total, bonus) in [
            ("级别37/15", "(物品贡献: 21)"),
            ("级别21/15", "(物品贡献: 22)"),
            ("级别5/15", "(物品贡献: 0)"),
            ("级别4/15", "物品贡献: 3"),
            ("级别4/15", "(物品贡献: +3)"),
            ("级别5/15", "(物品贡献: 4294967296)"),
            ("级别/15", "(物品贡献: 1)"),
        ] {
            assert_eq!(read(total, bonus), None);
        }
        let mut lines = vec![
            line("技能", 30),
            line("级别6/15", 87),
            line("(物品贡献: 4)", 129),
        ];
        lines[2].x += 38;
        assert!(Tooltip::read(&lines, rect).is_none());
        lines[2].x -= 38;
        lines.push(line("另一技能", 36));
        assert!(Tooltip::read(&lines, rect).is_none());
    }
    #[test]
    #[ignore = "requires packaged ONNX Runtime"]
    fn item_contribution_from_the_same_tooltip() {
        let mut worker = crate::native_ocr::OcrWorker::start_paragon(std::path::Path::new(
            "../../data/assets/ocr",
        ))
        .unwrap();
        for (name, title, total) in [
            ("warlock-fortyone", "炽焰尖啸", 41),
            ("warlock-sixth", "恶鬼轰击", 37),
        ] {
            let im = image(name);
            for (w, h) in [(2560u32, 1440u32), (1920, 1080), (1280, 720)] {
                let im = image::imageops::resize(&im, w, h, image::imageops::FilterType::Triangle);
                let frame = frame(&im);
                let rect = locate(&frame).unwrap_or_else(|| panic!("{name} {w}"));
                let bytes = crate::panel_text::copy(&frame, rect);
                let response = worker
                    .read_crop(rect, h as usize, &bytes, false)
                    .unwrap()
                    .unwrap();
                let tip = Tooltip::read(&response.lines, rect).unwrap_or_else(|| {
                    panic!(
                        "{name} {w} {rect:?} {:?}",
                        response
                            .lines
                            .iter()
                            .map(|l| (&l.text, l.x, l.y, l.w, l.h))
                            .collect::<Vec<_>>()
                    )
                });
                assert_eq!(
                    (tip.name.as_str(), tip.displayed, tip.limit, tip.spent),
                    (title, total, 15, 15)
                );
            }
        }
    }
    #[test]
    #[ignore = "requires D4_SKILL_EXPORT and packaged ONNX Runtime"]
    fn stationary_card_finishes_and_loses_its_result_on_change() {
        let path =
            std::path::PathBuf::from(std::env::var("D4_SKILL_EXPORT").unwrap()).join("25xA-1.json");
        let data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let build = serde_json::from_value::<crate::build_data::BuildData>(data["build"].clone())
            .unwrap()
            .with_skill_plans();
        let variant = &build.variants[4];
        let engine = panel_text::Engine::new(std::path::Path::new("../../data"));
        let mut reader = Reader::default();
        let image_a = image("warlock-sixth");
        let image_b = image("warlock-fortyone");
        let deadline = Instant::now() + Duration::from_secs(15);
        let result = loop {
            if let Some(v) = reader.update(
                &engine,
                Some(variant),
                &frame(&image_a),
                false,
                Instant::now(),
            ) {
                break v;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!((result.spent, result.displayed), (15, 37));
        assert!(variant
            .nodes
            .iter()
            .any(|node| node.id == result.id && node.name == "恶鬼轰击"));
        assert_eq!(
            reader.update(
                &engine,
                Some(variant),
                &frame(&image_b),
                true,
                Instant::now()
            ),
            None
        );
        assert_eq!(
            reader.update(&engine, None, &frame(&image_b), false, Instant::now()),
            None
        );
        let mut tip = Tooltip {
            name: "炽焰尖啸".into(),
            displayed: 41,
            limit: 15,
            spent: 15,
        };
        assert_eq!(tip.bind(variant, result.rect), None);
        tip.name = "恶鬼轰击".into();
        tip.limit = 10;
        assert_eq!(tip.bind(variant, result.rect), None);
    }
}
