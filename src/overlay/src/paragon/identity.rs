//! Only needed when the class emblem, bar and resource globe are hidden.
//! Grid occupancy is shared by several classes. Compare crest artwork and
//! the positions of normal attribute icons against all applicable classes.
use super::{evidence::CATALOG, *};
use crate::character_class::CharacterClass;
use image::GrayImage;
use std::sync::LazyLock;

struct Shape {
    model: Rotated<'static>,
    art: Vec<(CharacterClass, GrayImage)>,
    attributes: Vec<(CharacterClass, &'static [u16])>,
}

static SHAPES: LazyLock<Vec<Shape>> = LazyLock::new(|| {
    let mut shapes: Vec<Shape> = vec![];
    for hero in CharacterClass::ALL {
        for (id, board) in &CATALOG.boards[hero.id()] {
            let model = Rotated::new(id, &board.definition, 0);
            let index = shapes
                .iter()
                .position(|s| s.model.cells == model.cells)
                .unwrap_or_else(|| {
                    shapes.push(Shape {
                        model,
                        art: vec![],
                        attributes: vec![],
                    });
                    shapes.len() - 1
                });
            let data = crate::panel_assets::get(&board.art).expect("verified paragon sprite");
            let img = image::load_from_memory(data).unwrap().to_rgba8();
            let alpha = GrayImage::from_fn(img.width(), img.height(), |x, y| {
                image::Luma([img.get_pixel(x, y)[3]])
            });
            shapes[index].art.push((hero, alpha));
            shapes[index].attributes.push((hero, &board.attributes));
        }
    }
    shapes
});

fn symbol_score(img: &GrayImage, frame: &Frame<'_>, x: f32, y: f32, pitch: f32) -> f32 {
    let mut best = 0f32;
    for scale in [0.48, 0.54, 0.58, 0.62, 0.67] {
        let size = (pitch * scale).round() as u32;
        if size < 10 {
            continue;
        }
        let mask = image::imageops::resize(img, size, size, image::imageops::FilterType::Triangle);
        let edge = size as i32;
        let (left, top) = (
            (x - size as f32 * 0.5).round() as i32,
            (y - size as f32 * 0.5).round() as i32,
        );
        let mut sample = vec![0; (size * size) as usize];
        for dx in -2..=2 {
            for dy in -2..=2 {
                if left + dx < 0
                    || top + dy < 0
                    || left + dx + edge > frame.width as i32
                    || top + dy + edge > frame.height as i32
                {
                    continue;
                }
                for (j, value) in sample.iter_mut().enumerate() {
                    let u = left + dx + j as i32 % edge;
                    let v = top + dy + j as i32 / edge;
                    *value = frame.pixels[4 * (v as usize * frame.width + u as usize) + 1];
                }
                if let Some(corr) = crate::ui_layout::correlation(mask.as_raw(), &sample) {
                    best = best.max(corr);
                }
            }
        }
    }
    best
}

// All four normal node masks come from the client. The same mask can be
// seen in any class, so a single hit is never a class vote.
static ATTRIBUTES: LazyLock<Vec<(u16, GrayImage)>> = LazyLock::new(|| {
    let mut ids = Vec::new();
    for shape in SHAPES.iter() {
        for &(_, attrs) in &shape.attributes {
            for &id in attrs {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
    }
    ids.sort_unstable();
    ids.into_iter()
        .filter_map(|id| {
            let img = image::load_from_memory(crate::panel_assets::get(&format!("cell-{id}"))?)
                .ok()?
                .to_rgba8();
            Some((
                id,
                GrayImage::from_fn(img.width(), img.height(), |x, y| {
                    image::Luma([img.get_pixel(x, y)[3]])
                }),
            ))
        })
        .collect()
});

struct AttributeReader {
    masks: Vec<(u16, GrayImage)>,
    range: i32,
}
impl AttributeReader {
    fn new(pitch: f32) -> Option<Self> {
        if pitch < 30. || ATTRIBUTES.len() != 4 {
            return None;
        }
        let n = (pitch * 0.48).round() as u32;
        let masks = ATTRIBUTES
            .iter()
            .map(|(id, img)| {
                (
                    *id,
                    image::imageops::resize(img, n, n, image::imageops::FilterType::Triangle),
                )
            })
            .collect();
        Some(Self {
            masks,
            range: (pitch * 0.10).round().clamp(3., 8.) as i32,
        })
    }

    fn read(&self, frame: &Frame<'_>, field: Field, x: f32, y: f32) -> Option<u16> {
        let size = self.masks.first()?.1.width() as usize;
        let left = (x - size as f32 * 0.5).round() as i32;
        let top = (y - size as f32 * 0.5).round() as i32;
        let reach = self.range;
        if !field.covers((left - reach) as f32, (top - reach) as f32, frame)
            || !field.covers(
                (left + size as i32 + reach) as f32,
                (top + size as i32 + reach) as f32,
                frame,
            )
        {
            return None;
        }
        let mut sample = vec![0; size * size];
        let mut scores = [0f32; 4];
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let offset = ((top + dy) as usize * frame.width + (left + dx) as usize) * 4;
                for (row, patch) in sample.chunks_exact_mut(size).enumerate() {
                    let start = offset + row * frame.width * 4;
                    for (v, pixel) in patch
                        .iter_mut()
                        .zip(frame.pixels[start..start + size * 4].chunks_exact(4))
                    {
                        *v = pixel[1];
                    }
                }
                for (best, (_, mask)) in scores.iter_mut().zip(&self.masks) {
                    if let Some(score) = crate::ui_layout::correlation(mask.as_raw(), &sample) {
                        *best = best.max(score);
                    }
                }
            }
        }
        let mut order = [0, 1, 2, 3];
        order.sort_unstable_by(|&a, &b| scores[b].total_cmp(&scores[a]));
        let score = scores[order[0]];
        (score >= 0.78 && score - scores[order[1]] >= 0.12).then_some(self.masks[order[0]].0)
    }
}

fn class_from_pattern(
    classes: &[(CharacterClass, &[u16])],
    observed: &[(usize, u16)],
) -> Option<CharacterClass> {
    if classes.len() < 2 || observed.len() < 8 || observed.iter().all(|&(_, v)| v == observed[0].1)
    {
        return None;
    }
    let mut votes = classes
        .iter()
        .map(|&(hero, attrs)| {
            (
                hero,
                observed
                    .iter()
                    .filter(|&&(i, id)| attrs.get(i) == Some(&id))
                    .count(),
            )
        })
        .collect::<Vec<_>>();
    votes.sort_unstable_by_key(|v| std::cmp::Reverse(v.1));
    let (hero, count) = votes[0];
    (count * 10 >= observed.len() * 9 && count >= votes[1].1 + 3).then_some(hero)
}

fn normal_pattern(
    reader: &AttributeReader,
    shape: &Shape,
    frame: &Frame<'_>,
    field: Field,
    board: &Match<'_>,
    alignment: &Alignment,
    marks: &mut Vec<((f32, f32), f32)>,
) -> Option<CharacterClass> {
    let mut observed = Vec::new();
    let mut centers = Vec::new();
    // Probe across the whole board, not a group of adjacent copies of a stat.
    let positions: Vec<_> = shape
        .model
        .cells
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| (v == 1).then_some(i))
        .collect();
    for chunk in 0..4 {
        for index in (chunk..positions.len()).step_by(4) {
            let i = positions[index];
            let (r, c) = rotate(i / SIDE, i % SIDE, board.board.rotation);
            let (x, y) = alignment.point(board.x + c as i32, board.y + r as i32);
            if let Some(id) = reader.read(frame, field, x, y) {
                observed.push((index, id));
                centers.push(((x, y), alignment.pitch() * 0.48));
            }
        }
        if observed.len() >= 18 {
            break;
        }
    }
    let hero = class_from_pattern(&shape.attributes, &observed)?;
    marks.extend(centers);
    Some(hero)
}

pub(crate) fn identify(
    frame: &Frame<'_>,
    field: Field,
) -> Option<crate::character_class::PanelMatch> {
    let grid = frame.grid(field)?;
    let models = SHAPES
        .iter()
        .flat_map(|shape| {
            (0..4).map(move |turn| {
                let original = &shape.model;
                let mut cells = [0; SIDE * SIDE];
                for (index, &value) in original.cells.iter().enumerate() {
                    let (row, col) = rotate(index / SIDE, index % SIDE, turn);
                    cells[row * SIDE + col] = value;
                }
                Rotated {
                    id: original.id,
                    rotation: turn,
                    cells,
                }
            })
        })
        .collect::<Vec<_>>();
    let (alignment, boards, _) = locate_grid(frame, field, &models, &grid, None)?;
    let pitch = alignment.pitch();
    let mut reader = None;
    let mut winner = None;
    let mut marks = Vec::new();
    for board in boards.iter().filter(|b| b.score >= 1.29) {
        let index = board
            .board
            .cells
            .iter()
            .position(|&v| matches!(v, START | 4))?;
        let (x, y) = alignment.point(
            board.x + (index % SIDE) as i32,
            board.y + (index / SIDE) as i32,
        );
        let shape = SHAPES.iter().find(|s| s.model.id == board.board.id)?;
        // A single candidate is insufficient: we need to measure separation
        // from the closest other class, not just accept a generic silhouette.
        if shape.art.len() < 2 {
            continue;
        }
        let mut crest = None;
        if field.covers(x, y, frame) {
            let mut scored: Vec<_> = shape
                .art
                .iter()
                .map(|(class, img)| (*class, symbol_score(img, frame, x, y, pitch)))
                .collect();
            scored.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
            let (class, score) = scored[0];
            if score >= 0.72 && score - scored[1].1 >= 0.105 {
                crest = Some(class);
                marks.push(((x, y), pitch * 0.6));
            }
        }
        let pattern = reader
            .get_or_insert_with(|| AttributeReader::new(pitch))
            .as_ref()
            .and_then(|r| normal_pattern(r, shape, frame, field, board, &alignment, &mut marks));
        for class in [crest, pattern].into_iter().flatten() {
            if winner.is_some_and(|prior| prior != class) {
                return None;
            }
            winner = Some(class);
        }
    }
    Some(crate::character_class::PanelMatch::new(
        winner?, frame, marks,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_eight_crest_templates_have_distinct_sources() {
        assert_eq!(CATALOG.boards.len(), 8);
        let root = SHAPES
            .iter()
            .find(|s| s.model.cells.contains(&START))
            .unwrap();
        assert_eq!(root.art.len(), 8);
        for (hero, alpha) in &root.art {
            assert_eq!(
                root.art.iter().filter(|(_, other)| other == alpha).count(),
                1,
                "{hero:?}"
            );
        }
    }
    #[test]
    fn identical_attribute_layouts_need_independent_crest_evidence() {
        let root = SHAPES
            .iter()
            .find(|s| s.model.cells.contains(&START))
            .unwrap();
        assert_eq!(ATTRIBUTES.len(), 4);
        for &(hero, attrs) in &root.attributes {
            let mut observed = attrs.iter().copied().enumerate().collect::<Vec<_>>();
            let common = matches!(hero, CharacterClass::Sorcerer | CharacterClass::Necromancer);
            assert_eq!(
                class_from_pattern(&root.attributes, &observed),
                (!common).then_some(hero)
            );
            assert_eq!(class_from_pattern(&root.attributes, &observed[..7]), None);
            for (_, value) in &mut observed {
                *value = attrs[0];
            }
            assert_eq!(class_from_pattern(&root.attributes, &observed), None);
        }
    }

    #[test]
    fn client_crests_are_distinguishable_on_the_same_real_starter_grid() {
        let mut img = image::open("../../test/fixtures/paragon/eternal-zoom.png")
            .unwrap()
            .to_rgba8();
        for p in img.pixels_mut() {
            p.0.swap(0, 2);
        }
        let (width, height) = (img.width() as usize, img.height() as usize);
        let Some(CharacterTab::Paragon(field)) = (Frame {
            pixels: img.as_raw(),
            width,
            height,
        })
        .character_tab() else {
            panic!()
        };
        let shape = SHAPES
            .iter()
            .find(|s| s.model.cells.contains(&START))
            .unwrap();
        let mut previous: Option<crate::character_class::PanelMatch> = None;
        for (hero, alpha) in &shape.art {
            let glyph =
                image::imageops::resize(alpha, 17, 17, image::imageops::FilterType::Lanczos3);
            for y in 649..674 {
                for x in 2265..2290 {
                    let ink = if (2269..2286).contains(&x) && (653..670).contains(&y) {
                        glyph.get_pixel(x - 2269, y - 653)[0]
                    } else {
                        0
                    };
                    let value = 32 + (u16::from(ink) * 3 / 4) as u8;
                    img.put_pixel(x, y, image::Rgba([value - 10, value, value + 9, 255]));
                }
            }
            let frame = Frame {
                pixels: img.as_raw(),
                width,
                height,
            };
            let result = identify(&frame, field).unwrap();
            assert_eq!(result.hero, *hero, "{hero:?}");
            assert!(result.still_visible(&frame));
            assert!(previous.is_none_or(|p| !p.still_visible(&frame)));
            previous = Some(result);
        }
    }

    #[test]
    fn full_board_can_prove_class_without_a_bar_or_tab_but_the_lattice_alone_cannot() {
        for name in ["eternal-zoom.png", "root.jpg"] {
            let mut img = image::open(format!("../../test/fixtures/paragon/{name}"))
                .unwrap()
                .to_rgba8();
            for p in img.pixels_mut() {
                p.0.swap(0, 2);
            }
            let (width, height) = (img.width() as usize, img.height() as usize);
            let frame = Frame {
                pixels: img.as_raw(),
                width,
                height,
            };
            let Some(CharacterTab::Paragon(field)) = frame.character_tab() else {
                panic!()
            };
            assert_eq!(
                identify(&frame, field).map(|answer| answer.hero),
                Some(CharacterClass::Barbarian),
                "{name}"
            );
            if name == "eternal-zoom.png" {
                for y in 647..674 {
                    for x in 2265..2290 {
                        img.get_pixel_mut(x, y).0.fill(0);
                    }
                }
                assert_eq!(
                    identify(
                        &Frame {
                            pixels: img.as_raw(),
                            width,
                            height
                        },
                        field
                    )
                    .map(|answer| answer.hero),
                    None
                );
            }
        }
    }
}
