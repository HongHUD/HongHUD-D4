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
pub(super) struct Row {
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
    rows: Vec<Row>,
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
    spec: Spec,
    assets: HashMap<String, Arc<image::RgbaImage>>,
}
// Direct2D bitmaps belong to their render target. Keep only the current
// item's art on the persistent DC/flip target, never a transient atlas surface.
pub(super) struct Art {
    target: ID2D1RenderTarget,
    images: HashMap<String, ID2D1Bitmap>,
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
            assets.insert(id.to_owned(), asset);
        }
        Some(Item { spec, assets })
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
        &self.spec.rows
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
        let mut lines = vec![];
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
            let wide: Vec<_> = row
                .runs
                .iter()
                .flat_map(|(_, s)| s.encode_utf16())
                .collect();
            let text = f
                .CreateTextLayout(
                    &wide,
                    if heading { &title } else { &normal },
                    right - x,
                    4096.,
                )
                .ok()?;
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

    unsafe fn upload(&self, rt: &ID2D1RenderTarget) -> Option<Art> {
        let mut images = HashMap::new();
        for (id, img) in &self.assets {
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
            images.insert(id.clone(), bmp);
        }
        Some(Art { target: rt.clone(), images })
    }

    pub unsafe fn paint(&self, rt: &ID2D1RenderTarget, layout: &Layout, art: &mut Option<Art>) -> Option<()> {
        if art.as_ref().is_none_or(|a| &a.target != rt) {
            *art = self.upload(rt);
        }
        let images = &art.as_ref()?.images;
        let draw = |id: &str, dst: D2D_RECT_F, src: Option<&D2D_RECT_F>| {
            if let Some(b) = images.get(id) {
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
        let brush = |hex| rt.CreateSolidColorBrush(&color(hex), None).ok();
        rt.FillRectangle(&rect(0., 0., 436., h), &brush(0x141215)?);
        draw("card-base", rect(3., 3., 430., h - 6.), None);
        let skin = format!("tooltip-{}", self.spec.grade);
        if let Some(img) = self.assets.get(&skin) {
            let dx = [14., 88., 348., 422.];
            let dy = [14., 88., h - 88., h - 14.];
            let cuts = |size: u32| [0., 128., size as f32 - 128., size as f32];
            let sx = cuts(img.width());
            let sy = cuts(img.height());
            for i in 0..3 {
                for j in 0..3 {
                    draw(
                        &skin,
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
        icon(&self.spec.art, 312., 43., 86.);
        let quality = match self.spec.grade.as_str() {
            "legendary" => 0xffa746,
            "unique" => 0xffcca0,
            "mythic" => 0xe4a6ff,
            "set" => 0x8feb79,
            "rare" => 0xffe46f,
            "magic" => 0x92a3ff,
            _ => 0xe0d5c5,
        };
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
            let base = match row.kind.as_str() {
                _ if row.seal => 0xa0d687,
                _ if row.core => 0xffdf8d,
                "title" | "item-affect" | "item-type" => quality,
                "item-power" | "interval" => 0xb7a996,
                "item-quality" => 0xa3aaff,
                _ => 0xd6cabc,
            };
            let mut start = 0;
            for (tone, s) in &row.runs {
                let range = DWRITE_TEXT_RANGE {
                    startPosition: start,
                    length: s.encode_utf16().count() as u32,
                };
                let ink = match tone.as_str() {
                    "interval" => 0xb7a996,
                    "gold" | "temper-label" => 0xf4b865,
                    "roll" if row.crit => 0xdaa4ff,
                    "roll" => 0xfff464,
                    "rune-name" => 0xffdf8d,
                    _ => base,
                };
                text.SetDrawingEffect(&brush(ink)?, range).ok()?;
                if row.core {
                    text.SetUnderline(true, range).ok()?;
                }
                start += range.length;
            }
            rt.DrawTextLayout(
                D2D_POINT_2F {
                    x: line.x,
                    y: line.y,
                },
                text,
                &brush(base)?,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            // Layouts outlive render targets. Release device-specific brush references.
            text.SetDrawingEffect(
                None,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: start,
                },
            )
            .ok()?;
        }
        Some(())
    }
}
