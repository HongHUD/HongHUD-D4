//! Read the bag independently of tooltip OCR. Every visible copy of a
//! requested rune is eligible, but it must beat the full client catalog.
use crate::{
    build_data::BuildData, character_class::ClassFrame, matcher::RectI, panel_assets,
    paragon::Frame, ui_layout,
};
use std::sync::LazyLock;

const SIDE: usize = 17;
const N: usize = SIDE * SIDE;
const STEP: f32 = 2.2;
const MIN: f32 = 0.75;
const MARGIN: f32 = 0.12;

struct Template {
    icon: u32,
    samples: [u8; N],
}

fn offset(i: usize) -> f32 {
    (i as f32 - (SIDE / 2) as f32) * STEP
}

// The native square art and the taller seasonal art both fill one cell.
// Keep the central inscription, excluding corners and the stack count.
static TEMPLATES: LazyLock<Vec<Template>> = LazyLock::new(|| {
    panel_assets::INDEX
        .keys()
        .filter_map(|key| {
            let icon = key.strip_prefix("rune-")?.parse().ok()?;
            let im = image::load_from_memory(panel_assets::get(key)?)
                .ok()?
                .into_rgba8();
            let (w, h) = (im.width() as f32, im.height() as f32);
            let samples = std::array::from_fn(|i| {
                let x = w * (0.5 + offset(i % SIDE) / 73.5);
                let y = h * 0.5 + offset(i / SIDE) * w / 73.5;
                let [_, g, _, a] = im.get_pixel(x as u32, y as u32).0;
                ((g as u32 * a as u32 + 22 * (255 - a as u32)) / 255) as u8
            });
            Some(Template { icon, samples })
        })
        .collect()
});

pub(crate) struct Plan {
    wanted: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Matches(u64);

fn center(cell: usize, w: i32, h: i32) -> (f32, f32) {
    let s = h as f32 / 1440.;
    (
        w as f32 - (97. + (cell % 11) as f32 * 73.5) * s,
        (1016. + (cell / 11) as f32 * 108.5) * s,
    )
}
impl Matches {
    pub fn boxes(self, w: i32, h: i32) -> impl Iterator<Item = RectI> {
        let px = move |v: f32| (v * h as f32 / 1440.).round() as i32;
        (0..33)
            .filter(move |&i| self.0 & (1 << i) != 0)
            .map(move |i| {
                let (x, y) = center(i, w, h);
                RectI {
                    x: x.round() as i32 - px(33.),
                    y: y.round() as i32 - px(50.),
                    w: px(66.),
                    h: px(100.),
                }
            })
    }
}

impl Plan {
    pub fn new(build: &BuildData, index: usize) -> Option<Self> {
        let gear = build
            .variants
            .get(index)?
            .source
            .as_ref()?
            .fields
            .get("gear")?
            .as_object()?;
        let mut wanted = Vec::new();
        for slot in gear.keys() {
            if let Some(items) = build.sockets_for_slot(index, slot) {
                for r in items.runes {
                    let id = r.rune.icon;
                    if !wanted.contains(&id)
                        && build.rune_catalog().filter(|r| r.icon == id).count() == 1
                    {
                        wanted.push(id);
                    }
                }
            }
        }
        (!wanted.is_empty()).then_some(Self { wanted })
    }

    #[cfg(test)]
    pub fn read(&self, f: &Frame<'_>) -> Option<Matches> {
        self.read_with_evidence(f, None)
    }

    pub(crate) fn read_with_evidence(
        &self,
        f: &Frame<'_>,
        gpu: Option<crate::capture::Evidence>,
    ) -> Option<Matches> {
        if !ui_layout::valid(f) {
            return None;
        }
        let mut class = ClassFrame::new(f.pixels, f.width, f.height)?;
        class.gpu = gpu;
        if !class.socketables_visible() {
            return None;
        }
        let _probe = crate::telemetry::span("rune_bag");
        let mut bits = 0;
        for cell in 0..33 {
            if self.match_cell(f, cell).is_some() {
                bits |= 1 << cell;
            }
        }
        (bits != 0).then_some(Matches(bits))
    }

    fn match_cell(&self, f: &Frame<'_>, cell: usize) -> Option<(u32, f32)> {
        let s = f.height as f32 / 1440.;
        let (cx, cy) = center(cell, f.width as i32, f.height as i32);
        let pad = offset(SIDE - 1) * s + 2.;
        if cx < pad || cy < pad || cx + pad >= f.width as f32 || cy + pad >= f.height as f32 {
            return None;
        }
        let mut samples = [[0u8; N]; 9];
        for i in 0..N {
            let x = (cx + offset(i % SIDE) * s).floor() as usize;
            let y = (cy + offset(i / SIDE) * s).floor() as usize;
            for (shift, row) in samples.iter_mut().enumerate() {
                row[i] = f.pixels[4 * ((y + shift / 3 - 1) * f.width + x + shift % 3 - 1) + 1];
            }
        }
        // Most cells are not targets. Compare those with just the requested
        // symbols before paying for a second pass over competing symbols.
        let score = |t: &Template| {
            samples
                .iter()
                .filter_map(|p| ui_layout::correlation(&t.samples, p))
                .fold(0f32, f32::max)
        };
        let (icon, best) = TEMPLATES
            .iter()
            .filter(|t| self.wanted.contains(&t.icon))
            .map(|t| (t.icon, score(t)))
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        if best < MIN
            || TEMPLATES
                .iter()
                .any(|t| t.icon != icon && score(t) > best - MARGIN)
        {
            return None;
        }
        Some((icon, best))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source() -> image::RgbaImage {
        let mut img = image::open("../../test/fixtures/gems/season-gem-amethyst-focus.png")
            .unwrap()
            .into_rgba8();
        for p in img.pixels_mut() {
            p.0.swap(0, 2);
        }
        img
    }
    fn frame(im: &image::RgbaImage) -> Frame<'_> {
        Frame {
            pixels: im,
            width: im.width() as usize,
            height: im.height() as usize,
        }
    }
    #[test]
    fn all_real_symbols_win_against_the_entire_catalog() {
        let im = source();
        let f = frame(&im);
        let expected = [
            2231096102, 2231096143, 2231096144, 2231096105, 2231096072, 2231096107, 3128664804,
            3128664776, 3128664768, 3128664774, 3128664770,
        ];
        let plan = Plan {
            wanted: expected.to_vec(),
        };
        assert_eq!(TEMPLATES.len(), 44);
        let found: Vec<_> = (0..11).map(|i| plan.match_cell(&f, i)).collect();
        assert_eq!(
            found.iter().map(|v| v.map(|v| v.0)).collect::<Vec<_>>(),
            expected.map(Some),
            "{found:?}"
        );
        assert_eq!(plan.read(&f), Some(Matches(0x7ff)));
    }
    #[test]
    fn all_copies_but_no_gems_occluded_slots_or_other_tabs() {
        let mut im = source();
        let plan = Plan {
            wanted: vec![3128664804],
        };
        let first = plan.read(&frame(&im));
        assert_eq!(first, Some(Matches(1 << 6)));
        let cell = image::imageops::crop_imm(&im, 1989, 970, 65, 90).to_image();
        image::imageops::overlay(&mut im, &cell, 1989, 1078);
        assert_eq!(plan.read(&frame(&im)), Some(Matches((1 << 6) | (1 << 17))));
        for y in 995..1035 {
            for x in 1998..2040 {
                im.put_pixel(x, y, image::Rgba([10, 10, 10, 255]));
            }
        }
        assert_eq!(plan.read(&frame(&im)), Some(Matches(1 << 17)));
        im.as_mut()[900 * 2560 * 4..960 * 2560 * 4].fill(0);
        assert_eq!(plan.read(&frame(&im)), None);
    }
}
