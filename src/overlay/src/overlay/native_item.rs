use super::*;
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};
use windows::Win32::Graphics::{
    Direct2D::{
        Common::D2D_SIZE_U, ID2D1Bitmap, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        D2D1_BITMAP_PROPERTIES,
    },
    DirectWrite::{DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_RANGE},
};

#[derive(serde::Deserialize)]
struct RawRow {
    pub label: String,
    pub roll: String,
    kind: String,
    runs: Vec<(String, String)>,
    icon: String,
    core: bool,
    crit: bool,
    seal: bool,
}
#[derive(serde::Deserialize)]
struct Spec {
    revision: u64,
    variant: usize,
    index: usize,
    grade: String,
    art: String,
    rows: Vec<RawRow>,
}

pub(super) struct Row {
    pub label: String,
    pub roll: String,
    kind: String,
    icon: String,
    core: bool,
    wide: Box<[u16]>,
    base: u32,
    effects: Box<[(u32, DWRITE_TEXT_RANGE)]>,
}
impl Row {
    fn prepare(row: RawRow, quality: u32) -> Self {
        let base = match row.kind.as_str() {
            _ if row.seal => 0xa0d687,
            _ if row.core => 0xffdf8d,
            "title" | "item-affect" | "item-type" => quality,
            "item-power" | "interval" => 0xb7a996,
            "item-quality" => 0xa3aaff,
            _ => 0xd6cabc,
        };

        let mut wide = Vec::new();
        let mut effects = Vec::new();
        for (tone, s) in row.runs {
            let start = wide.len();
            wide.extend(s.encode_utf16());
            if wide.len() == start {
                continue;
            }
            let ink = match tone.as_str() {
                "interval" => 0xb7a996,
                "gold" | "temper-label" => 0xf4b865,
                "roll" if row.crit => 0xdaa4ff,
                "roll" => 0xfff464,
                "rune-name" => 0xffdf8d,
                _ => base,
            };

            if ink != base {
                effects.push((
                    ink,
                    DWRITE_TEXT_RANGE {
                        startPosition: start as u32,
                        length: (wide.len() - start) as u32,
                    },
                ));
            }
        }
        Self {
            label: row.label,
            roll: row.roll,
            kind: row.kind,
            icon: row.icon,
            core: row.core,
            wide: wide.into_boxed_slice(),
            base,
            effects: effects.into_boxed_slice(),
        }
    }
    fn range(&self) -> DWRITE_TEXT_RANGE {
        DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: self.wide.len() as u32,
        }
    }
}
const FRAME: [&str; 10] = [
    "card-base",
    "card-divider",
    "card-tl",
    "card-tr",
    "card-bl",
    "card-br",
    "card-top",
    "card-bottom",
    "card-left",
    "card-right",
];
#[derive(Default)]
pub(super) struct Atlas(HashMap<String, Weak<image::RgbaImage>>);
pub(super) struct Item {
    rows: Vec<Row>,
    skin: String,
    art: String,
    assets: HashMap<String, Arc<image::RgbaImage>>,
}
// Only immutable embedded game art is shared between slots. Direct2D bitmaps
// belong to one target, so a transient atlas must never borrow a DC bitmap.
const ART_BYTES: usize = 16 * 1024 * 1024;
pub(super) struct Art {
    target: ID2D1RenderTarget,
    images: HashMap<String, (ID2D1Bitmap, usize)>,
    // Only the fixed native palette below supplies these keys.
    brushes: HashMap<u32, ID2D1SolidColorBrush>,
}
impl Atlas {
    // Decode only embedded 74542 art, once per live resource. No UI thread I/O.
    pub fn read(&mut self, bytes: &[u8], key: (u64, usize, usize)) -> Option<Item> {
        let spec: Spec = serde_json::from_slice(bytes).ok()?;
        if (spec.revision, spec.variant, spec.index) != key
            || spec.rows.len() > 64
            || !spec.rows.iter().any(|r| r.kind == "title")
        {
            return None;
        }
        self.0.retain(|_, v| v.strong_count() > 0);
        let skin = format!("tooltip-{}", spec.grade);
        let mut assets = HashMap::new();
        let mut remaining = ART_BYTES;
        for id in FRAME
            .into_iter()
            .chain([skin.as_str(), spec.art.as_str()])
            .chain(spec.rows.iter().map(|r| r.icon.as_str()))
        {
            if id.is_empty() || assets.contains_key(id) {
                continue;
            }
            let Some(data) = crate::panel_assets::get(id) else {
                continue;
            };
            let asset = if let Some(img) = self.0.get(id).and_then(Weak::upgrade) {
                img
            } else {
                let mut img = image::load_from_memory(data).ok()?.into_rgba8();
                for p in img.pixels_mut() {
                    let [r, g, b, a] = p.0;
                    let premul = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
                    p.0 = [premul(b), premul(g), premul(r), a];
                }
                let img = Arc::new(img);
                self.0.insert(id.into(), Arc::downgrade(&img));
                img
            };
            remaining = remaining.checked_sub(asset.as_raw().len())?;
            assets.insert(id.to_owned(), asset);
        }
        let quality = match spec.grade.as_str() {
            "legendary" => 0xffa746,
            "unique" => 0xffcca0,
            "mythic" => 0xe4a6ff,
            "set" => 0x8feb79,
            "rare" => 0xffe46f,
            "magic" => 0x92a3ff,
            _ => 0xe0d5c5,
        };
        let rows = spec
            .rows
            .into_iter()
            .map(|r| Row::prepare(r, quality))
            .collect();
        Some(Item {
            rows,
            skin,
            art: spec.art,
            assets,
        })
    }
}

pub(super) struct Line {
    pub y: f32,
    pub h: f32,
    x: f32,
    width: f32,
    text: Option<IDWriteTextLayout>,
}
pub(super) struct Layout {
    pub height: u32,
    pub lines: Vec<Line>,
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
fn color(hex: u32) -> D2D1_COLOR_F {
    let c = |n: u32| ((hex >> n) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: c(16),
        g: c(8),
        b: c(0),
        a: 1.,
    }
}
impl Item {
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
    pub unsafe fn layout(&self, f: &IDWriteFactory) -> Option<Layout> {
        let font = |title: bool| {
            f.CreateTextFormat(
                if title {
                    w!("SimSun")
                } else {
                    w!("Microsoft YaHei UI")
                },
                None,
                if title {
                    DWRITE_FONT_WEIGHT_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                if title { 23. } else { 18. },
                w!("zh-CN"),
            )
            .ok()
        };
        let title = font(true)?;
        let normal = font(false)?;
        let mut lines = Vec::with_capacity(self.rows.len());
        let mut y: f32 = 33.;
        let mut head = true;
        for row in self.rows() {
            if row.kind == "item-rule" {
                y = y.max(140.);
                lines.push(Line {
                    y,
                    h: 24.,
                    x: 35.,
                    width: 0.,
                    text: None,
                });
                y += 24.;
                head = false;
                continue;
            }
            let heading = row.kind == "title";
            let x = if row.icon.is_empty() || heading {
                35.
            } else {
                60.
            };
            let right = if head {
                if heading && !row.icon.is_empty() {
                    278.
                } else {
                    305.
                }
            } else {
                401.
            };
            let text = f
                .CreateTextLayout(
                    &row.wide,
                    if heading { &title } else { &normal },
                    right - x,
                    4096.,
                )
                .ok()?;
            if row.core && !row.wide.is_empty() {
                text.SetUnderline(true, row.range()).ok()?;
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            text.GetMetrics(&mut m).ok()?;
            let h = m.height.ceil().max(if heading { 33. } else { 25. });
            if row.kind == "item-affect" {
                y += 3.;
            }
            lines.push(Line {
                y,
                h,
                x,
                width: m.width,
                text: Some(text),
            });
            y += h;
        }
        let height = y.ceil() as u32 + 37;
        (height <= 1600).then_some(Layout { height, lines })
    }

    pub(super) fn asset_sizes(&self) -> impl Iterator<Item = (&str, usize)> {
        self.assets
            .iter()
            .map(|(key, img)| (key.as_str(), img.as_raw().len()))
    }

    unsafe fn upload(&self, rt: &ID2D1RenderTarget, art: &mut Art) -> Option<()> {
        let missing: usize = self
            .asset_sizes()
            .filter(|(id, _)| !art.images.contains_key(*id))
            .map(|(_, size)| size)
            .sum();
        if missing == 0 {
            return Some(());
        }
        // On pressure retain the active frame, grade skin and common icons.
        let used: usize = art.images.values().map(|(_, bytes)| bytes).sum();
        if used + missing > ART_BYTES || art.images.len() + self.assets.len() > 128 {
            art.images.retain(|id, _| self.assets.contains_key(id));
        }
        for (id, img) in &self.assets {
            if art.images.contains_key(id) {
                continue;
            }
            let bmp = rt
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: img.width(),
                        height: img.height(),
                    },
                    Some(img.as_ptr().cast()),
                    img.width() * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.,
                        dpiY: 96.,
                    },
                )
                .ok()?;
            art.images.insert(id.clone(), (bmp, img.as_raw().len()));
        }
        Some(())
    }

    pub unsafe fn paint(
        &self,
        rt: &ID2D1RenderTarget,
        layout: &Layout,
        art: &mut Option<Art>,
    ) -> Option<()> {
        if art.as_ref().is_none_or(|a| &a.target != rt) {
            *art = Some(Art {
                target: rt.clone(),
                images: HashMap::new(),
                brushes: HashMap::new(),
            });
        }
        let art = art.as_mut()?;
        self.upload(rt, art)?;
        let images = &art.images;
        let draw = |id: &str, dst: D2D_RECT_F, src: Option<&D2D_RECT_F>| {
            if let Some((b, _)) = images.get(id) {
                rt.DrawBitmap(
                    b,
                    Some(&dst),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    src.map(|r| r as *const _),
                )
            }
        };
        let icon = |id: &str, x: f32, y: f32, size: f32| {
            if let Some(img) = self.assets.get(id) {
                let k = size / img.width().max(img.height()) as f32;
                let w = img.width() as f32 * k;
                let h = img.height() as f32 * k;
                draw(
                    id,
                    rect(x + (size - w) / 2., y + (size - h) / 2., w, h),
                    None,
                );
            }
        };
        let h = layout.height as f32;
        let brushes = &mut art.brushes;
        let mut brush = |hex| {
            if let Some(cached) = brushes.get(&hex) {
                return Some(cached.clone());
            }
            let created = rt.CreateSolidColorBrush(&color(hex), None).ok()?;
            brushes.insert(hex, created.clone());
            Some(created)
        };
        rt.FillRectangle(&rect(0., 0., 436., h), &brush(0x141215)?);
        draw("card-base", rect(3., 3., 430., h - 6.), None);
        let skin = self.skin.as_str();
        if let Some(img) = self.assets.get(skin) {
            let dx = [14., 88., 348., 422.];
            let dy = [14., 88., h - 88., h - 14.];
            let cuts = |size: u32| [0., 128., size as f32 - 128., size as f32];
            let sx = cuts(img.width());
            let sy = cuts(img.height());
            for i in 0..3 {
                for j in 0..3 {
                    draw(
                        skin,
                        rect(dx[i], dy[j], dx[i + 1] - dx[i], dy[j + 1] - dy[j]),
                        Some(&rect(sx[i], sy[j], sx[i + 1] - sx[i], sy[j + 1] - sy[j])),
                    );
                }
            }
        }
        for (id, x, y, w, l) in [
            ("card-top", 61., 0., 314., 62.),
            ("card-bottom", 61., h - 62., 314., 62.),
            ("card-left", 0., 61., 62., h - 122.),
            ("card-right", 374., 61., 62., h - 122.),
            ("card-tl", 0., 0., 62., 62.),
            ("card-tr", 374., 0., 62., 62.),
            ("card-bl", 0., h - 62., 62., 62.),
            ("card-br", 374., h - 62., 62., 62.),
        ] {
            draw(id, rect(x, y, w, l), None);
        }
        icon(&self.art, 312., 43., 86.);
        for (row, line) in self.rows().iter().zip(&layout.lines) {
            let Some(text) = &line.text else {
                if let Some(i) = self.assets.get("card-divider") {
                    draw(
                        "card-divider",
                        rect(35., line.y + 6., 198., 11.),
                        Some(&rect(0., 0., i.width() as f32 * 0.54, i.height() as f32)),
                    );
                }
                continue;
            };
            if row.kind == "title" {
                icon(&row.icon, 36. + line.width, line.y + 3., 20.)
            } else {
                icon(
                    &row.icon,
                    34.,
                    line.y + 1.,
                    if row.icon == "card-bullet" { 16. } else { 22. },
                )
            }

            let painted = (|| {
                for &(ink, range) in &row.effects {
                    text.SetDrawingEffect(&brush(ink)?, range).ok()?;
                }
                rt.DrawTextLayout(
                    D2D_POINT_2F {
                        x: line.x,
                        y: line.y,
                    },
                    text,
                    &brush(row.base)?,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                Some(())
            })();
            // Release device-specific effects before reusing this layout on another target.
            if !row.effects.is_empty() {
                text.SetDrawingEffect(None, row.range()).ok()?;
            }
            painted?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ink_ranges_use_utf16_offsets_and_skip_default_ink() {
        let raw = serde_json::from_value(serde_json::json!({
            "kind":"title", "icon":"", "core":false, "crit":true, "seal":false,
            "label":"", "roll":"", "runs":[["","力🎯"],["roll","12"],["gold",""],["","点"]]
        }))
        .unwrap();
        let row = Row::prepare(raw, 0xffa746);
        assert_eq!(String::from_utf16(&row.wide).unwrap(), "力🎯12点");
        assert_eq!(row.base, 0xffa746);
        assert_eq!(row.effects.len(), 1);
        let (color, range) = row.effects[0];
        assert_eq!((color, range.startPosition, range.length), (0xdaa4ff, 3, 2));
    }
}
