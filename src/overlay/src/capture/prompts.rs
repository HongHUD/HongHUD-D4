//! Xbox inline glyphs. Each search box belongs to one strip, in 1200-high
//! client layout units. Only the templates are resampled.
use image::{
    imageops::{resize, FilterType},
    GrayImage,
};
use std::sync::LazyLock;

const IDS: [u32; 4] = [4288280551, 228125613, 4289466472, 229311534];
// Distance from right (or center for the last two), y, horizontal radius,
// vertical radius. Allow the leading shoulder to move by a whole icon.
const AREAS: [[i32; 4]; 8] = [
    [414, 34, 87, 12],
    [38, 34, 20, 12], // MainInGameMenu
    [378, 771, 32, 13],
    [63, 771, 24, 13], // InventoryGrid
    [510, 116, 72, 23],
    [266, 116, 72, 23], // SkillTree side panel
    [149, 34, 65, 12],
    [-149, 34, 65, 12], // centered vendor navigation
];
const WIDTHS: [[i32; 5]; 2] = [[33, 35, 37, 39, 41], [36, 38, 40, 42, 44]];
const SAMPLES: usize = 128;

fn area(index: usize, h: usize) -> [i32; 4] {
    let [x, y, rx, ry] = AREAS[index].map(|n| (n as f32 * h as f32 / 1200.).round() as i32);
    [x, y, rx.min(511), ry.min(127)]
}

pub(super) fn append(h: usize, data: &mut Vec<u32>) {
    static GLYPHS: LazyLock<[GrayImage; 4]> = LazyLock::new(|| {
        IDS.map(|id| {
            let bytes = crate::scene_symbols::bytes(&format!("scene-{id}")).expect("Xbox glyph");
            let src = image::load_from_memory(bytes).unwrap().into_rgba8();
            GrayImage::from_fn(src.width(), src.height(), |x, y| {
                let [_, g, _, a] = src.get_pixel(x, y).0.map(u32::from);
                image::Luma([((g * a + 20 * (255 - a)) / 255) as u8])
            })
        })
    });
    for i in 0..AREAS.len() {
        data.extend(area(i, h).map(|n| n as u32));
    }
    for (i, glyph) in GLYPHS.iter().enumerate() {
        for width in WIDTHS[i / 2] {
            let w = ((width as usize * h + 600) / 1200).max(1) as u32;
            let height = ((w * glyph.height() + glyph.width() / 2) / glyph.width()).max(1);
            let art = resize(glyph, w, height, FilterType::Triangle);
            data.push(w | (height << 16));
            // Visit all 16 x 8 cells, interleaving the border and glyph strokes.
            for j in 0..SAMPLES {
                let k = (j * 53) % SAMPLES;
                let x = (2 * (k as u32 % 16) + 1) * w / 32;
                let y = (2 * (k as u32 / 16) + 1) * height / 16;
                data.push(x | (y << 12) | ((art.get_pixel(x, y)[0] as u32) << 24));
            }
        }
    }
}

pub(super) fn groups(h: usize) -> (u32, u32, u32) {
    let max = |j: usize| {
        (0..AREAS.len())
            .map(|i| area(i, h)[j] as u32)
            .max()
            .unwrap()
    };
    (
        (max(2) * 2 + 1).div_ceil(32),
        (max(3) * 2 + 1).div_ceil(4),
        8,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Glyph {
    pub x: i32,
    pub y: i32,
    /// Normalized template correlation in thousandths.
    pub score: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) enum Strip {
    #[default]
    Absent,
    Uncertain,
    Xbox([Glyph; 2]),
}

impl Glyph {
    // The template peak is a search seed. Measure the neutral plate on the
    // original client pixels so transparent padding never moves a tab.
    fn refine(&mut self, pixels: &[u8], (w, h): (usize, usize), allow_dim: bool) -> bool {
        let s = h as f32 / 1200.;
        let (dx, dy) = ((21. * s).ceil() as i32, (17. * s).ceil() as i32);
        if self.x < dx || self.y < dy || self.x + dx >= w as i32 || self.y + dy >= h as i32 {
            return false;
        }
        // Only corroborated pairs may use local contrast. Compare the plate
        // with the immediate exterior on both sides of the template peak.
        let cutoff = if allow_dim {
            let green = |x: f32, y: f32| {
                let x = self.x + (s * x).round() as i32;
                let y = self.y + (s * y).round() as i32;
                pixels[4 * (y as usize * w + x as usize) + 1]
            };
            let mut inside: [u8; 16] =
                std::array::from_fn(|i| green((i % 4) as f32 * 6. - 9., (i / 4) as f32 * 6. - 9.));
            let mut outside: [u8; 16] = std::array::from_fn(|i| {
                green(if i < 8 { -19. } else { 19. }, (i % 8) as f32 * 3. - 10.)
            });
            inside.sort_unstable();
            outside.sort_unstable();
            let (bg, plate) = (outside[8], inside[12]);
            if plate.saturating_sub(bg) < 30 {
                return false;
            }
            (bg + (plate - bg) / 2).min(100)
        } else {
            100
        };
        // Grow only through contiguous plate rows around the matched glyph.
        // A nearby tooltip header or bright scenery can occupy the rest of
        // the search window. Neither should enlarge the measured button.
        let mut bounds = [i32::MAX, i32::MAX, 0, 0];
        let mut count = 0;
        for direction in [-1, 1] {
            for j in i32::from(direction == 1)..=dy {
                let y = self.y + j * direction;
                let mut run = 0;
                let (mut left, mut right, mut support) = (i32::MAX, 0, 0);
                for x in self.x - dx..=self.x + dx {
                    let i = 4 * (y as usize * w + x as usize);
                    let [b, g, r] = [pixels[i], pixels[i + 1], pixels[i + 2]];
                    if g < cutoff || g.abs_diff(r) > 32 || g.abs_diff(b) > 39 {
                        run = 0;
                        continue;
                    }
                    run += 1;
                    if run >= 3 {
                        left = left.min(x - run + 1);
                        right = x + 1;
                        support += if run == 3 { 3 } else { 1 };
                    }
                }
                if (support as f32) < 6. * s || left > self.x || right <= self.x {
                    if j == 0 {
                        return false;
                    }
                    break;
                }
                bounds[0] = bounds[0].min(left);
                bounds[1] = bounds[1].min(y);
                bounds[2] = bounds[2].max(right);
                bounds[3] = bounds[3].max(y + 1);
                count += support;
            }
        }
        if bounds[0] == i32::MAX || (count as f32) < 200. * s * s {
            return false;
        }
        let [x, y, right, bottom] = bounds;
        let (width, height) = (right - x, bottom - y);
        if !(23. * s..=39. * s).contains(&(width as f32))
            || !(16. * s..=30. * s).contains(&(height as f32))
            || ((x + right) as f32 * 0.5 - self.x as f32).abs() > 3. * s
            || ((y + bottom) as f32 * 0.5 - self.y as f32).abs() > 3. * s
        {
            return false;
        }
        self.x = x;
        self.y = y;
        self.width = width as u16;
        self.height = height as u16;
        true
    }
    pub(crate) fn center(self) -> (f32, f32) {
        (
            self.x as f32 + self.width as f32 / 2.,
            self.y as f32 + self.height as f32 / 2.,
        )
    }
}

impl Prompts {
    pub(super) fn refine(
        &mut self,
        pixels: &[u8],
        size: (usize, usize),
        tabs: Option<crate::ui_layout::BagTabs>,
    ) {
        let dim_bag = matches!(self.bag, Strip::Xbox([l, r]) if l.score.min(r.score) >= 850
            && tabs.is_some_and(|grid| grid.matches_triggers((l.x + r.x) as f32 * 0.5, size)));
        // The tree strip has a separate trigger pair. Only very strong
        // templates qualify here. Its two titles and plates still decide the page.
        let dim_tree = matches!(self.tree, Strip::Xbox([l, r]) if l.score.min(r.score) >= 900);
        for (strip, allow_dim) in [
            (&mut self.nav, false),
            (&mut self.bag, dim_bag),
            (&mut self.tree, dim_tree),
            (&mut self.vendor, false),
        ] {
            if let Strip::Xbox(pair) = strip {
                if !pair.iter_mut().all(|p| p.refine(pixels, size, allow_dim)) {
                    *strip = Strip::Uncertain;
                }
            }
        }
        if let (Some(grid), Some((x, _))) = (tabs, self.bag.center()) {
            if !grid.matches_triggers(x, size) {
                self.bag = Strip::Uncertain;
            }
        }
    }
}

impl Strip {
    // First icon in MainMenuStack, measured from the visible LB plate.
    // Half a prompt plus half an icon pitch (65 width, -2 spacing).
    pub(crate) fn first_icon(self, h: usize) -> Option<f32> {
        let Self::Xbox([left, _]) = self else {
            return None;
        };
        Some(left.center().0 + (20. + 63. / 2.) * (h as f32 / 1200.))
    }

    pub(crate) fn center(self) -> Option<(f32, f32)> {
        let Self::Xbox([l, r]) = self else {
            return None;
        };
        Some((
            (l.center().0 + r.center().0) / 2.,
            (l.center().1 + r.center().1) / 2.,
        ))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Prompts {
    pub nav: Strip,
    pub bag: Strip,
    pub tree: Strip,
    pub vendor: Strip,
}

fn pair(left: Option<Glyph>, right: Option<Glyph>, height: usize, span: (i32, i32)) -> Strip {
    let (Some(l), Some(r)) = (left, right) else {
        return if left.is_none() && right.is_none() {
            Strip::Absent
        } else {
            Strip::Uncertain
        };
    };
    let scale = height as f32 / 1200.;
    let gap = (r.x - l.x) as f32 / scale;
    if l.y.abs_diff(r.y) as f32 > 4. * scale || !(span.0 as f32..=span.1 as f32).contains(&gap) {
        return Strip::Uncertain;
    }
    Strip::Xbox([l, r])
}

pub(super) fn decode(words: &[u32], (w, h): (usize, usize)) -> Prompts {
    let glyph = |i: usize| {
        let word = words[i];
        if word == 0 {
            return None;
        }
        let [x, y, rx, ry] = area(i, h);
        let anchor = if i < 6 { w } else { w / 2 };
        Some(Glyph {
            x: anchor as i32 - x - rx + (word & 1023) as i32,
            y: y - ry + ((word >> 10) & 255) as i32,
            score: (word >> 18) as u16,
            width: 0,
            height: 0,
        })
    };
    Prompts {
        nav: pair(glyph(0), glyph(1), h, (315, 435)),
        bag: pair(glyph(2), glyph(3), h, (298, 332)),
        tree: pair(glyph(4), glyph(5), h, (175, 315)),
        vendor: pair(glyph(6), glyph(7), h, (190, 415)),
    }
}

#[test]
fn native_templates_fit_shader_layout() {
    // Check the packed client assets and dispatch bounds without a test frame.
    for h in [1080, 1351, 1440, 2160] {
        let mut data = Vec::new();
        append(h, &mut data);
        assert_eq!(data.len(), 32 + 4 * 5 * 129);
        let (nx, ny, nz) = groups(h);
        assert_eq!(nz, 8);
        for zone in data[..32].chunks_exact(4) {
            assert!(2 * zone[2] < nx * 32 && 2 * zone[2] < 1024);
            assert!(2 * zone[3] < ny * 4 && 2 * zone[3] < 256);
        }
        for template in data[32..].chunks_exact(129) {
            let (w, h) = (template[0] & 65535, template[0] >> 16);
            for &sample in &template[1..] {
                assert!(sample & 4095 < w && (sample >> 12) & 4095 < h);
            }
        }
    }
}
