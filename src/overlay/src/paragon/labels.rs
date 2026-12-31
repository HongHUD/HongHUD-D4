//! Caption placement is display-only. The guide keeps the original cells,
//! connection proof, labels and portal positions even when text moves to the HUD.
use super::{Alignment, MarkKind, Match, ParagonView, RectI, SIDE};

// Keep unselected nodes and covered cells out of caption space too. Use
// the same rotated mask as the atlas, without sampling the screen again.
#[derive(PartialEq)]
pub(super) struct LabelBoard {
    origin: (f32, f32),
    step: (f32, f32),
    rows: [u32; SIDE],
    title: Option<BoardTitle>,
}

impl LabelBoard {
    pub(super) fn new(m: &Match<'_>, alignment: &Alignment) -> Self {
        Self {
            origin: alignment.point(m.x, m.y),
            step: (alignment.step_x, alignment.step_y),
            rows: m.board.occupied_rows(),
            title: None,
        }
    }

    fn occupied(&self, r: RectI, offset: (f32, f32)) -> bool {
        // Grid coordinates are node centres. Expand the pill into the cell
        // edges plus a small margin for rail fit, stroke and antialiasing.
        let extent = |pos: i32, span: i32, origin: f32, step: f32| {
            let cell = |n: i32| (n as f32 - origin) / step + 0.5;
            let start = (cell(pos - 2).floor() as usize).min(SIDE);
            let end = (cell(pos + span + 2).ceil() as usize).min(SIDE);
            start..end
        };
        let x = extent(r.x, r.w, self.origin.0 + offset.0, self.step.0);
        let y = extent(r.y, r.h, self.origin.1 + offset.1, self.step.1);
        let mask = (1u32 << x.end) - (1u32 << x.start);
        self.rows[y].iter().any(|row| row & mask != 0)
    }
}

// Identification belongs to the observed board. The optional second line
// describes the current guide, never the other way around.
#[derive(PartialEq)]
struct BoardTitle {
    current: String,
    action: Option<String>,
}

impl BoardTitle {
    fn new(name: &str, turns: u8, target: Option<(&str, u8, bool)>, listed: bool) -> Self {
        let current = format!("{name} · 顺时针 {turns} 次");
        let action = match target {
            Some((goal, n, false)) => Some(format!("换为{goal} · 顺时针 {n} 次")),
            Some((_, n, true)) if n != turns => {
                Some(format!("再顺时针转 {} 次", (n + 4 - turns) % 4))
            }
            None if !listed => Some("当前攻略未选用".to_owned()),
            _ => None,
        };
        Self { current, action }
    }
}

fn label_width(text: &str) -> i32 {
    (text
        .chars()
        .map(|c| match c {
            ' ' => 5.,
            '·' => 7.,
            c if c.is_ascii() => 9.6,
            _ => 16.,
        })
        .sum::<f32>()
        + 18.)
        .ceil() as i32
}

impl ParagonView {
    pub(crate) fn observed_board(&self) -> Option<&str> {
        self.label_boards
            .iter()
            .find_map(|b| Some(b.title.as_ref()?.current.as_str()))
    }

    pub(super) fn record_board(
        &mut self,
        build: &super::BuildData,
        m: &Match<'_>,
        alignment: &Alignment,
        target: Option<&super::ParagonBoard>,
        listed: bool,
    ) {
        let Some(actual) = build.paragon_boards.get(m.board.id) else {
            return;
        };
        let target = target.and_then(|t| {
            let def = build.paragon_boards.get(&t.id)?;
            (t.rotation < 4).then_some((def.name.as_str(), t.rotation, t.id == m.board.id))
        });
        let mut board = LabelBoard::new(m, alignment);
        board.title = Some(BoardTitle::new(
            &actual.name,
            m.board.rotation,
            target,
            listed,
        ));
        self.label_boards.push(board);
    }

    pub(super) fn reserve_board(&mut self, m: &Match<'_>, alignment: &Alignment) {
        // A cached link may protect cells from captions, but must never supply a name.
        if !self
            .label_boards
            .iter()
            .any(|b| b.origin == alignment.point(m.x, m.y))
        {
            self.label_boards.push(LabelBoard::new(m, alignment));
        }
    }

    // Titles and node captions share the game controls, tooltip and panel clip.
    fn clear_for_caption(&self, r: RectI, width: i32, height: i32, placed: &Captions<'_>) -> bool {
        let (left, top, right, bottom) = (r.x - 3, r.y - 3, r.x + r.w + 3, r.y + r.h + 3);
        let clip = self.clip;
        let overlaps =
            |b: RectI| left < b.x + b.w && right > b.x && top < b.y + b.h && bottom > b.y;
        if left < clip.x.max(0)
            || right > (clip.x + clip.w).min(width)
            || top < clip.y.max(42)
            || bottom > (clip.y + clip.h).min(height)
            || self.hover_rect.is_some_and(overlaps)
            || self.controls.iter().copied().any(overlaps)
            || self.orientation_ok.is_some_and(overlaps)
            || placed.placed.iter().any(|(_, b)| overlaps(*b))
            || placed.titles.iter().any(|(_, b, _)| overlaps(*b))
        {
            return false;
        }
        if self.full_board {
            return right <= width * 775 / 1000 || top >= height * 138 / 1000;
        }
        // The preview title sits inside the clipped playfield.
        top >= height * 168 / 1000
            || bottom <= height * 98 / 1000
            || left >= width / 2 + height * 225 / 1000
            || right <= width / 2 - height * 225 / 1000
    }

    fn place_board_titles<'a>(&'a self, result: &mut Captions<'a>, width: i32, height: i32) {
        let (dx, dy) = self.display_offset;
        let clip = self.clip;
        for board in &self.label_boards {
            let Some(title) = &board.title else { continue };
            // The solved origin is the first cell centre, including for a
            // rotated board. Intersect its outer edges with the visible panel.
            let left = board.origin.0 + dx - board.step.0 * 0.5;
            let top = board.origin.1 + dy - board.step.1 * 0.5;
            let x0 = left.ceil().max(clip.x.max(0) as f32) as i32 + 8;
            let y0 = top.ceil().max(clip.y.max(42) as f32) as i32 + 8;
            let x1 = ((left + SIDE as f32 * board.step.0).floor() as i32)
                .min(clip.x + clip.w)
                .min(width)
                - 8;
            let y1 = ((top + SIDE as f32 * board.step.1).floor() as i32)
                .min(clip.y + clip.h)
                .min(height)
                - 8;
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let clear = |r: RectI| {
                self.clear_for_caption(r, width, height, result)
                    && !board.occupied(r, self.display_offset)
            };
            // Search from the upper left at cell boundaries. Never cross a
            // seam, cover a socket, or place the title on the neighbouring board.
            let locate = |w, h| {
                let axis = |start: i32, end: i32, origin: f32, step: f32, span: i32| {
                    std::iter::once(start)
                        .chain((0..SIDE).map(move |n| (origin + n as f32 * step).ceil() as i32 + 4))
                        .filter(move |&v| v >= start && v + span <= end)
                };
                let mut best = None;
                for y in axis(y0, y1, top, board.step.1, h) {
                    for x in axis(x0, x1, left, board.step.0, w) {
                        if x > x0 + (x1 - x0) / 2 {
                            break;
                        }
                        let r = RectI { x, y, w, h };
                        if clear(r) {
                            let cost = (x - x0) + 2 * (y - y0);
                            if cost == 0 {
                                return Some(r);
                            }
                            if best.is_none_or(|(d, _)| cost < d) {
                                best = Some((cost, r));
                            }
                            break;
                        }
                    }
                }
                best.map(|(_, r)| r)
            };
            let w = label_width(&title.current);
            if let Some((action, r)) = title
                .action
                .as_deref()
                .and_then(|action| locate(w.max(label_width(action)), 49).map(|r| (action, r)))
            {
                result.titles.push((&title.current, r, Some(action)));
            } else if let Some(r) = locate(w, 24) {
                result.titles.push((&title.current, r, None));
            } else {
                result.summary.get_or_insert(&title.current);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Captions<'a> {
    pub placed: Vec<(&'a super::Mark, RectI)>,
    pub summary: Option<&'a str>,
    pub titles: Vec<(&'a str, RectI, Option<&'a str>)>,
}

// A gate cue must stay on its exit. A detached glyph name is useful only
// for a single visible socket and never takes priority over a board title.
fn summary_label<'a>(board: Option<&'a str>, glyph: Option<&'a str>, visible_glyphs: usize) -> Option<&'a str> {
    if visible_glyphs == 1 { board.or(glyph) } else { board }
}

impl ParagonView {
    pub(crate) fn captions(&self, width: i32, height: i32) -> Captions<'_> {
        let mut result = Captions::default();
        let mut visible_glyphs = 0;
        let mut unplaced_glyph = None;
        for (mark, (x, y)) in self.visible_marks(width, height) {
            let glyph = mark.kind == MarkKind::Glyph;
            visible_glyphs += usize::from(glyph);
            let Some(text) = mark.label.as_deref() else {
                continue;
            };
            // Keep the 15 px board font.
            let w = (text
                .chars()
                .map(|c| if c.is_ascii() { 9.6 } else { 16. })
                .sum::<f32>()
                + 14.)
                .ceil()
                .max(56.) as i32;
            let (w, h) = if glyph { (w + 32, 30) } else { (w, 21) };
            let (cx, cy) = (x.round() as i32, y.round() as i32);
            // Search the four sides before the diagonals. Only unselected
            // cells may be used when there is no completely empty space.
            let gap = (mark.pitch * 0.5).ceil() as i32 + 5;
            let rect = |x, y| RectI { x, y, w, h };
            let mut positions = [
                rect(cx - w / 2, cy - gap - h),
                rect(cx - w / 2, cy + gap),
                rect(cx + gap, cy - h / 2),
                rect(cx - gap - w, cy - h / 2),
                rect(cx + gap, cy - gap - h),
                rect(cx + gap, cy + gap),
                rect(cx - gap - w, cy - gap - h),
                rect(cx - gap - w, cy + gap),
            ];
            if glyph {
                positions[..4].rotate_left(2);
            }
            let free = |r: &RectI, allow_unselected: bool| {
                let (left, top, right, bottom) = (r.x - 3, r.y - 3, r.x + w + 3, r.y + h + 3);
                if !self.clear_for_caption(*r, width, height, &result)
                    || (!allow_unselected && self.label_boards.iter()
                        .any(|board| board.occupied(*r, self.display_offset)))
                {
                    return false;
                }
                self.visible_marks(width, height).all(|(m, (x, y))| {
                    let radius = m.ink_extent();
                    x + radius < left as f32 || x - radius > right as f32
                        || y + radius < top as f32 || y - radius > bottom as f32
                })
            };
            // At a smaller zoom the text can span several cells. Search
            // at most two more grid steps and choose the closest clear box.
            let nearby = || {
                let offset = |n: i32, span: i32| match n {
                    0 => -span / 2,
                    _ => {
                        let d = gap + ((n.abs() - 1) as f32 * mark.pitch).round() as i32;
                        if n > 0 { d } else { -d - span }
                    }
                };
                (-3i32..=3).flat_map(|dy| (-3i32..=3).map(move |dx| (dx, dy)))
                    .filter(|(dx, dy)| dx.abs() > 1 || dy.abs() > 1)
                    .map(|(dx, dy)| rect(cx + offset(dx, w), cy + offset(dy, h)))
                    .filter(|r| free(r, true))
                    .min_by_key(|r| (r.x + w / 2 - cx).pow(2) + (r.y + h / 2 - cy).pow(2))
            };
            let position = positions.iter().find(|r| free(r, false))
                .or_else(|| positions.iter().find(|r| free(r, true))).copied()
                .or_else(nearby);
            if let Some(rect) = position {
                result.placed.push((mark, rect));
            } else if glyph {
                unplaced_glyph = Some(text);
            }
        }
        self.place_board_titles(&mut result, width, height);
        result.summary = summary_label(result.summary, unplaced_glyph, visible_glyphs);
        result
    }
}

#[cfg(test)]
mod title_tests {
    use super::*;

    #[test]
    fn only_one_unplaced_glyph_can_use_an_empty_summary() {
        let (board, glyph) = (Some("血怒"), Some("旋风"));
        assert_eq!(summary_label(None, glyph, 1), glyph);
        assert_eq!(summary_label(None, None, 1), None);
        for count in [0, 2, 3] {
            assert_eq!(summary_label(None, glyph, count), None);
        }
        for count in 0..=3 {
            assert_eq!(summary_label(board, glyph, count), board);
        }
    }

    #[test]
    fn board_name_and_absolute_turns_do_not_follow_the_guide() {
        for actual in 0..4 {
            let current = format!("本盘 · 顺时针 {actual} 次");
            for goal in 0..4 {
                let same = BoardTitle::new("本盘", actual, Some(("本盘", goal, true)), true);
                assert_eq!(same.current, current);
                let remaining = (goal + 4 - actual) % 4;
                assert_eq!(
                    same.action,
                    (remaining != 0).then(|| format!("再顺时针转 {remaining} 次"))
                );
                let other = BoardTitle::new("本盘", actual, Some(("目标盘", goal, false)), false);
                assert_eq!(other.current, current);
                assert_eq!(other.action, Some(format!("换为目标盘 · 顺时针 {goal} 次")));
            }
            assert_eq!(
                BoardTitle::new("本盘", actual, None, false)
                    .action
                    .as_deref(),
                Some("当前攻略未选用")
            );
            assert!(BoardTitle::new("本盘", actual, None, true).action.is_none());
        }
    }

    #[test]
    fn every_catalog_board_has_four_distinct_clockwise_node_masks_within_class() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/scene-paragon.json");
        let catalog: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for (hero, boards) in catalog["boards"].as_object().unwrap() {
            let mut masks = std::collections::HashSet::new();
            for (id, json) in boards.as_object().unwrap() {
                let board: crate::build_data::ParagonDefinition =
                    serde_json::from_value(json.clone()).unwrap();
                assert_eq!(board.cells.len(), SIDE * SIDE);
                assert!(!board.name.is_empty());
                for turns in 0..4 {
                    let rotated = crate::paragon::Rotated::new(id, &board, turns);
                    assert!(
                        masks.insert(rotated.occupied_rows()),
                        "ambiguous geometry: {hero} {id} {turns}"
                    );
                    for (i, &kind) in board.cells.iter().enumerate() {
                        let (mut x, mut y) = (i % SIDE, i / SIDE);
                        for _ in 0..turns {
                            (x, y) = (SIDE - 1 - y, x);
                        }
                        assert_eq!(rotated.cells[y * SIDE + x], kind);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paragon::{Frame, Mark, ParagonGuide};
    use std::path::Path;

    fn solve(file: &Path) -> ParagonView {
        solve_at(
            &mut ParagonGuide::new(Path::new("../../data")),
            file,
            (640., 420.),
        )
    }

    #[test]
    fn compact_socket_tooltip_clears_touching_rings_but_not_the_gate() {
        let file = |name: &str| Path::new("../../test/fixtures/paragon").join(name);
        let mut guide = ParagonGuide::new(Path::new("../../data"));
        let center = file("eternal-paragon-center.png");
        assert_eq!(
            solve_at(&mut guide, &center, (2094., 640.))
                .visible_marks(2560, 1440)
                .count(),
            32
        );
        for cursor in [(2093., 832.), (2094., 833.), (2095., 834.)] {
            let view = solve_at(&mut guide, &file("eternal-pg-socket.png"), cursor);
            assert!(!view.marks.is_empty(), "lost board");
            let tip = view.hover_rect.expect("short tooltip");
            assert!(tip.x <= 1497 && tip.x + tip.w >= 2064 && tip.y <= 677 && tip.y + tip.h >= 806);
            let visible: Vec<_> = view.visible_marks(2560, 1440).collect();
            assert_eq!(visible.len(), 28, "cursor {cursor:?} {tip:?}");
            for (_, (x, y)) in &visible {
                assert!(*x + 12. < 1497. || *x - 12. > 2064. || *y + 12. < 677. || *y - 12. > 806.);
            }
            assert!(visible.iter().any(|(m, _)| m.kind == MarkKind::Gate));
            let cues = view.captions(2560, 1440);
            // The tooltip does not cover either the socket or its caption.
            assert!(cues.placed.iter().any(|(t, _)| t.label.as_deref() == Some("利用")),
                "cursor {cursor:?}: glyph caption not placed, HUD {:?}", cues.summary);
            for (text, rect) in &cues.placed {
                let overlap = rect.x < tip.x + tip.w && rect.x + rect.w > tip.x
                    && rect.y < tip.y + tip.h && rect.y + rect.h > tip.y;
                assert!(!overlap, "caption {text:?} over tooltip {tip:?}");
            }
        }
        let clear = solve_at(&mut guide, &center, (2094., 833.));
        assert_eq!(clear.visible_marks(2560, 1440).count(), 32);
        assert_eq!(clear.hover_rect, None);
    }

    fn solve_at(guide: &mut ParagonGuide, file: &Path, cursor: (f32, f32)) -> ParagonView {
        let selected: crate::desktop_session::Selection =
            serde_json::from_str(include_str!("../../../../test/fixtures/paragon/25bm-v5.json")).unwrap();
        let mut image = image::open(file).unwrap().into_rgba8();
        for p in image.pixels_mut() {
            p.0.swap(0, 2);
        }
        let frame = Frame {
            pixels: image.as_raw(),
            width: image.width() as _,
            height: image.height() as _,
        };
        let class = crate::ClassFrame::new(frame.pixels, frame.width, frame.height).unwrap();
        let crate::scene::Scene::Paragon(field) = crate::scene::classify(&frame, class) else {
            panic!("expected paragon at {file:?}");
        };
        guide.update(
            &frame,
            field,
            &selected.build,
            &selected.build.variants[selected.variant],
            cursor,
            false,
        )
    }

    #[test]
    fn game_captions_keep_target_rings_and_unselected_nodes_clear() {
        for (file, width, height, count) in [
            ("eternal-paragon-center.png", 2560, 1440, 32),
            ("eternal-zoom.png", 2560, 1440, 29),
            ("root.jpg", 2048, 1152, 96),
            ("blood-rage.jpg", 2560, 1440, 65),
            ("blood-rage-pan.jpg", 2560, 1440, 81),
        ] {
            let mut view = solve(&Path::new("../../test/fixtures/paragon").join(file));
            assert_eq!(view.visible_marks(width, height).count(), count, "{file}");
            if file=="root.jpg" {
                assert_eq!(view.boards, ["开始", "血怒"]);
                assert_eq!(view.instruction.as_deref(), Some("「屠戮者」顺时针旋转 3 次"));
            }
            assert_eq!(view.orientation_ok.is_some(), file.starts_with("blood-rage"));
            let cues = view.captions(width, height);
            if std::env::var_os("D4_PARAGON_LABEL_TIMING").is_some() {
                use std::{hint::black_box, time::Instant};
                let t = Instant::now();
                for _ in 0..10000 {
                    black_box(black_box(&view).captions(width, height));
                }
                println!(
                    "{file} layout_ns={:.1}",
                    t.elapsed().as_nanos() as f64 / 10000.
                );
            }
            println!(
                "{file} {count} marks {:?} HUD {:?}",
                cues.placed, cues.summary
            );
            // Fallback captions may use unselected cells but must stay clear
            // of visible rings, controls and the hover card.
            for (text, rect) in &cues.placed {
                assert!(rect.x >= 0 && rect.y >= 0, "offscreen caption: {text:?} {rect:?}");
                assert!(rect.x + rect.w <= width && rect.y + rect.h <= height,
                    "caption outside viewport: {text:?} {rect:?}");
                if let Some(card) = view.hover_rect {
                    let overlap = rect.x < card.x + card.w && rect.x + rect.w > card.x
                        && rect.y < card.y + card.h && rect.y + rect.h > card.y;
                    assert!(!overlap, "caption over hover card: {text:?} {rect:?} {card:?}");
                }
                for control in &view.controls {
                    let overlap = rect.x < control.x + control.w && rect.x + rect.w > control.x
                        && rect.y < control.y + control.h && rect.y + rect.h > control.y;
                    assert!(!overlap, "caption over control: {text:?} {rect:?} {control:?}");
                }
            }
            if file.starts_with("eternal-") {
                // The entire caption must clear the socket.
                let glyph = cues.placed.iter().find(|(t, _)| t.label.as_deref() == Some("利用"))
                    .map(|(_, r)| *r).expect("glyph caption missing");
                let (mx, my) = view.visible_marks(width, height)
                    .find(|(m, _)| m.kind == MarkKind::Glyph)
                    .map(|(_, p)| p).expect("glyph mark missing");
                assert!(glyph.x as f32 > mx || ((glyph.x+glyph.w) as f32) < mx ||
                    glyph.y as f32 > my || ((glyph.y+glyph.h) as f32) < my,
                    "glyph caption {glyph:?} covers socket ({mx}, {my})");
                assert_eq!(cues.summary, None, "glyph name must not fall back to the top bar");
            }
            if file == "eternal-paragon-center.png" {
                let gate = cues.placed.iter().find(|(t, _)| t.label.as_deref() == Some("可接入·血怒"))
                    .map(|(_, r)| *r).expect("missing gate");
                assert!(gate.y + gate.h < 648);
                let old = gate;
                view.hover_rect = Some(old);
                let moved = view.captions(width, height);
                assert!(moved.placed.iter().all(|(_, r)| *r != old));
                assert_eq!(view.visible_marks(width, height).count(), 32);
            }
        }
    }

    #[test]
    #[ignore = "requires D4_LIVE_WGC with the enlarged eternal-paragon.png partial board"]
    fn unconfirmed_large_fragment_gets_no_labels() {
        let path = std::env::var_os("D4_LIVE_WGC").unwrap();
        let view = solve(&Path::new(&path).join("eternal-paragon.png"));
        let labels = view.captions(2560, 1440);
        assert!(view.marks.is_empty() && labels.placed.is_empty() && labels.summary.is_none());
    }

    #[test]
    fn glyph_caption_clears_socket_and_follows_drag() {
        let mut view = ParagonView {
            clip: RectI {
                x: 150,
                y: 160,
                w: 400,
                h: 320,
            },
            marks: vec![Mark {
                x: 308.,
                y: 318.,
                pitch: 32.,
                kind: MarkKind::Glyph,
                label: Some("利用".into()), active: Some(false), socket: None, glyph_matched: false,
            }],
            ..Default::default()
        };
        let label = |v: &ParagonView| v.captions(900, 600).placed.first().map(|(_, r)| *r);
        let first = label(&view).unwrap();
        assert!(first.x > 308 + 16);
        assert!(first.w >= 80 && first.h >= 28);
        assert_eq!(first.y + first.h / 2, 318);

        view.display_offset = (18., -7.);
        let shifted = label(&view).unwrap();
        assert_eq!((shifted.x - first.x, shifted.y - first.y), (18, -7));
        assert!(shifted.x > 326 + 16);
        assert_eq!(shifted.y + shifted.h / 2, 311);

        // Move away from a newly opened control.
        view.label_boards.push(LabelBoard {
            origin: (308., 286.),
            step: (32., 32.),
            rows: [1; SIDE],
            title: None,
        });
        view.controls.push(shifted);
        assert_ne!(label(&view).unwrap(), shifted);
        assert_eq!(view.captions(900, 600).summary, None);

        // Only an offscreen socket hides the name.
        view.display_offset = (500., 0.);
        assert!(label(&view).is_none());
        assert_eq!(view.captions(900, 600).summary, None);
    }
}
