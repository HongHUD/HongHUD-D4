//! Bag focus only invalidates equipment reads. Loose items never start OCR.
use super::{AffixScanner, RectI};
use crate::character_class::ClassFrame;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Focus {
    #[default]
    Equipment,
    Empty,
    // Paper doll above the selected socketables tab. Keep the slot in
    // the identity so moving directly between worn pieces revokes it.
    Worn {
        x: i32,
        y: i32,
        half_w: i32,
        half_h: i32,
    },
}

// Geometry only invalidates a previous hover. Card identity still requires
// a fresh frame and the normal visual checks.
pub(super) fn bag_cells(
    (width, height): (usize, usize),
    x: i32,
    y: Option<i32>,
) -> impl Iterator<Item = (i32, i32)> {
    let scale = height as f32 / 1440.;
    let px = move |n: f32| (n * scale).round() as i32;
    let column = (0..11)
        .map(|i| width as i32 - px(98.0 + i as f32 * 73.5))
        .find(|cx| (*cx - x).abs() <= px(37.));
    (0..3).filter_map(move |i| {
        let row = px(1015.5 + 108.5 * i as f32);
        y.is_none_or(|v| (v - row).abs() <= px(55.))
            .then_some((column?, row))
    })
}

pub(super) fn white_rail(
    frame: &[u8],
    (width, height): (usize, usize),
) -> impl Fn(i32, i32, bool, f32) -> bool + '_ {
    let scale = height as f32 / 1440.;
    let px = move |n: f32| (n * scale).round() as i32;
    let bright = move |x: i32, y: i32| {
        if !(0..width as i32).contains(&x) || !(0..height as i32).contains(&y) {
            return false;
        }
        let i = (y as usize * width + x as usize) * 4;
        frame[i] >= 161 && frame[i + 1] >= 178 && frame[i + 2] >= 180
    };
    move |cx: i32, cy: i32, vertical: bool, offset: f32| {
        (-3..=3).any(|d| {
            let a = px(offset + d as f32);
            (-3..=3)
                .filter(|&k| {
                    let b = px(k as f32 * if vertical { 12. } else { 8. });
                    if vertical {
                        bright(cx + a, cy + b)
                    } else {
                        bright(cx + b, cy + a)
                    }
                })
                .count()
                >= 5
        })
    }
}

pub(super) fn highlighted(frame: &[u8], size: (usize, usize), (x, y): (i32, i32)) -> bool {
    let rail = white_rail(frame, size);
    [-53., 53.].into_iter().all(|d| rail(x, y, false, d))
        && [-36., 36.].into_iter().all(|d| rail(x, y, true, d))
}

impl Focus {
    #[cfg(test)]
    pub(super) fn detect(
        frame: &[u8],
        (width, height): (usize, usize),
        x: i32,
        y: Option<i32>,
    ) -> Self {
        Self::detect_with(frame, (width, height), x, y, None)
    }

    pub(crate) fn detect_with(
        frame: &[u8],
        (width, height): (usize, usize),
        x: i32,
        y: Option<i32>,
        gpu: Option<crate::capture::Evidence>,
    ) -> Self {
        if !ClassFrame::new(frame, width, height).is_some_and(|mut class| {
            class.gpu = gpu;
            class.socketables_visible()
        }) {
            return Self::Equipment;
        }
        let scale = height as f32 / 1440.;
        let px = |n: f32| (n * scale).round() as i32;
        let rail = white_rail(frame, (width, height));
        // The tab changes only the bag. Worn slots have different spacing
        // and larger rims. The top edge can be split by a socket ornament.
        // Require both white sides and the base, never just cursor position.
        if let Some(y) = y.filter(|&y| y < px(900.)) {
            {
                let armor = (0..5).map(|i| (1993, 163 + i * 126, 42., 61.));
                let jewelry = (0..3).map(|i| (2478, 295 + i * 126, 42., 61.));
                let weapons = [
                    (1999, 806, 49., 70.),
                    (2197, 805, 41., 61.),
                    (2273, 805, 41., 61.),
                    (2471, 806, 49., 70.),
                ];
                for (cx, cy, half_w, half_h) in armor.chain(jewelry).chain(weapons) {
                    let (cx, cy) =
                        crate::ui_layout::Anchor::Right.xy(width as i32, height as i32, cx, cy);
                    if (x - cx).abs() <= px(half_w)
                        && (y - cy).abs() <= px(half_h)
                        && rail(cx, cy, true, -half_w)
                        && rail(cx, cy, true, half_w)
                        && rail(cx, cy, false, half_h)
                    {
                        return Self::Worn {
                            x: cx,
                            y: cy,
                            half_w: px(half_w),
                            half_h: px(half_h),
                        };
                    }
                }
            }
            return Self::Empty;
        }
        Self::Empty
    }

    pub(super) fn left_cell(self, cursor_x: i32, cursor_y: Option<i32>, _height: usize) -> bool {
        if let Self::Worn {
            x,
            y,
            half_w,
            half_h,
        } = self
        {
            return (cursor_x - x).abs() > half_w
                || cursor_y.is_none_or(|v| (v - y).abs() > half_h);
        }
        false
    }

    pub(super) fn bounds(self, card: RectI, height: usize) -> Option<RectI> {
        let Self::Worn { x, .. } = self else {
            return None;
        };
        let gap = x - card.x - card.w;
        // The tooltip sits immediately left of this cell. Reject a stale
        // neighbour's card and the opposite side of an equipment comparison.
        (gap >= height as i32 / 56 && gap <= height as i32 / 17).then_some(card)
    }
}

impl AffixScanner {
    pub(crate) fn set_inventory_y(&mut self, y: i32) {
        self.inventory_y = Some(y);
    }
}

#[cfg(test)]
mod tests {
    use super::super::BuildData;
    use super::*;
    use std::{
        path::{Path, PathBuf},
        time::{Duration, Instant},
    };

    fn build(id: &str) -> BuildData {
        let root = PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(id)).unwrap()).unwrap();
        serde_json::from_value::<BuildData>(raw["build"].clone())
            .unwrap()
            .with_item_power()
    }

    fn equipped_frame(slot: &str) -> image::RgbaImage {
        let path = format!("../../test/fixtures/gems/equipped-socket-{slot}.png");
        let mut img = image::open(path).unwrap().into_rgba8();
        for p in img.pixels_mut() {
            p.0.swap(0, 2);
        }
        img
    }

    #[test]
    fn adjacent_weapon_rims_require_the_hovered_white_border() {
        for (name, x, other) in [("main", 2197, 2273), ("offhand", 2273, 2197)] {
            let image = equipped_frame(name);
            let detect = |x| Focus::detect(&image, (2560, 1440), x, Some(805));
            let focus = detect(x);
            assert!(matches!(focus, Focus::Worn { x: cx, .. } if x == cx));
            assert_eq!(detect(other), Focus::Empty);
            assert!(focus.left_cell(other, Some(805), 1440));
        }
    }

    #[test]
    fn selected_socketables_do_not_disable_the_worn_column() {
        for (name, cy) in [("helm", 163), ("pants", 541)] {
            let mut image = equipped_frame(name);
            let detect =
                |img: &image::RgbaImage, x, y| Focus::detect(img, (2560, 1440), x, Some(y));
            let focus = detect(&image, 1995, cy);
            assert_eq!(
                focus,
                Focus::Worn {
                    x: 1993,
                    y: cy,
                    half_w: 42,
                    half_h: 61
                },
                "{name}"
            );
            assert_eq!(detect(&image, 1995, cy + 126), Focus::Empty);
            assert_eq!(detect(&image, 2200, cy), Focus::Empty);
            assert_eq!(detect(&image, 1995, 1230), Focus::Empty);
            assert!(focus.left_cell(1873, Some(1012), 1440));
            assert!(focus.left_cell(1995, Some(cy + 126), 1440));
            let card = RectI {
                x: 1390,
                y: 80,
                w: 550,
                h: 1050,
            };
            assert_eq!(focus.bounds(card, 1440), Some(card));
            assert!(focus.bounds(RectI { x: 1200, ..card }, 1440).is_none());
            for y in cy - 44..=cy + 44 {
                for x in 1944..1960 {
                    image.put_pixel(x, y as u32, image::Rgba([0; 4]));
                }
            }
            assert_eq!(detect(&image, 1995, cy), Focus::Empty);
        }
    }

    #[test]
    #[ignore = "requires D4_IMPORT_EXPORT and bundled onnxruntime.dll"]
    fn hovering_above_gems_reads_equipment_and_clears_on_exit() {
        let b = build("25BM-5.json");
        let mut scanner = AffixScanner::new(Path::new("../../data"), true);
        scanner.set_build(&b, vec![]);
        scanner.select_sockets(&b, 4);
        let size = (2560, 1440);
        for (name, x, y, power, rows, detail) in [
            ("helm", 1995, 166, 789, 5, "策尔 + 加尔 · 供品 300/25"),
            ("pants", 1988, 542, 762, 1, "宝石效果不同 · +30点力量 ×2"),
            ("sword-panel", 2472, 802, 850, 3, "莫尼 + 夸 · 供品 100/50"),
        ] {
            let img = equipped_frame(name);
            let update = |s: &mut AffixScanner, x, y, fresh| {
                s.set_inventory_y(y);
                s.update(
                    &img,
                    size,
                    &b.variants[4].gear_affixes,
                    true,
                    x,
                    fresh,
                    None,
                )
            };
            let before = scanner.scans_started();
            let start = Instant::now();
            while scanner.views()[0].is_none() {
                update(&mut scanner, x, y, true);
                assert!(
                    start.elapsed() < Duration::from_secs(3),
                    "{name} {:?} {:?} {:?}",
                    scanner.focus,
                    scanner.card_bounds(),
                    scanner.issue()
                );
                std::thread::sleep(Duration::from_millis(8));
            }
            let v = scanner.views()[0].unwrap();
            println!(
                "{name} {} {:?} {} {:?}",
                v.slot,
                v.rows,
                v.sockets.marks.len(),
                v.sockets.group("")
            );
            assert_eq!(v.power_line.map(|p| p.0), Some(power));
            assert_eq!(v.rows.len(), rows);
            assert!(v.sockets.group("").iter().any(|line| line.contains(detail)));
            match name {
                "helm" => assert_eq!(v.sockets.marks.len(), 6),
                "pants" => assert!(v.sockets.marks.is_empty()),
                "sword-panel" => {
                    assert_eq!(v.sockets.marks.len(), 6);
                    let lines = v.sockets.group("");
                    assert!(
                        lines
                            .iter()
                            .any(|line| line
                                .contains("实读 移动速度提高10%，持续10秒，最多可提高50%"))
                    );
                    assert!(lines
                        .iter()
                        .any(|line| line.contains("目录基础持续5秒 · 冷却1秒")));
                }
                _ => unreachable!(),
            }
            assert_eq!(scanner.scans_started(), before + 1);
            if name != "sword-panel" {
                update(&mut scanner, 1873, 1012, false);
                assert!(scanner.views()[0].is_none());
            }
            scanner.clear();
        }
    }

    #[test]
    fn loose_runes_and_gems_leave_the_ocr_worker_idle() {
        use crate::runtime::schedule::CardTask;
        let target: crate::build_data::GearAffixes = serde_json::from_value(serde_json::json!({
            "slot":"头盔", "name":"测试", "labels":[],"unresolved":0
        }))
        .unwrap();
        let targets = std::slice::from_ref(&target);
        for name in ["amethyst", "topaz", "ruby"] {
            let mut image = image::open(format!(
                "../../test/fixtures/gems/season-gem-{name}-focus.png"
            ))
            .unwrap()
            .into_rgba8();
            for p in image.pixels_mut() {
                p.0.swap(0, 2);
            }
            let mut scanner = AffixScanner::new(Path::new("../../data"), false);
            for y in [1015, 1124, 1232] {
                scanner.set_inventory_y(y);
                for i in 0..11 {
                    let x = 2462 - i * 73;
                    assert_eq!(
                        Focus::detect(&image, (2560, 1440), x, Some(y)),
                        Focus::Empty
                    );
                    let frame = crate::paragon::Frame {
                        pixels: &image,
                        width: 2560,
                        height: 1440,
                    };
                    let task = CardTask::Equipment(targets, Focus::default())
                        .at_pointer(&frame, (x, y), None)
                        .with_global(crate::runtime::schedule::CardPolicy::AllowGlobal, targets);
                    assert!(matches!(task, CardTask::Global(_)));
                    scanner.update_global(&image, (2560, 1440), targets, true, None);
                    assert_eq!(scanner.card_bounds(), [None; 2]);
                    assert_eq!(scanner.scans_started(), 0);
                }
            }
        }
    }
}
