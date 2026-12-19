use super::*;
use crate::{affix::TargetMark, matcher::RectI};
use image::ImageDecoder;
use std::{
    fs,
    io::Cursor,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant, SystemTime},
};
use windows::Win32::Graphics::Direct2D::{
    Common::D2D_SIZE_U, ID2D1Bitmap, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
};

#[derive(serde::Deserialize)]
struct Row {
    label: String,
    roll: String,
    y: u32,
    h: u32,
}
#[derive(serde::Deserialize)]
struct Header {
    revision: u64,
    variant: usize,
    index: usize,
    rows: Vec<Row>,
}
type Key = (u64, usize, usize);
struct Pixels {
    rows: Vec<Row>,
    height: u32,
    bgra: Vec<u8>,
}
struct Card {
    bitmap: ID2D1Bitmap,
    rows: Vec<Row>,
    height: u32,
    red: ID2D1SolidColorBrush,
}

#[derive(Default)]
pub(super) struct Cache {
    key: Option<Key>,
    checked: Option<Instant>,
    stamp: Option<SystemTime>,
    pending: Option<mpsc::Receiver<Option<Pixels>>>,
    card: Option<Card>,
}

fn decode(bytes: &[u8], key: Key) -> Option<Pixels> {
    let end = bytes.iter().position(|b| *b == b'\n')?;
    let header: Header = serde_json::from_slice(&bytes[..end]).ok()?;
    if (header.revision, header.variant, header.index) != key || header.rows.len() > 64 {
        return None;
    }
    let decoder = image::codecs::jpeg::JpegDecoder::new(Cursor::new(&bytes[end + 1..])).ok()?;
    let (width, height) = decoder.dimensions();
    if width != 436
        || !(60..=1600).contains(&height)
        || header
            .rows
            .iter()
            .any(|r| r.h == 0 || r.y.saturating_add(r.h) > height)
    {
        return None;
    }
    let mut bgra = image::DynamicImage::from_decoder(decoder)
        .ok()?
        .into_rgba8()
        .into_raw();
    for p in bgra.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    Some(Pixels {
        rows: header.rows,
        height,
        bgra,
    })
}

impl Pixels {
    unsafe fn upload(self, rt: &ID2D1RenderTarget) -> windows::core::Result<Card> {
        let bitmap = rt.CreateBitmap(
            D2D_SIZE_U {
                width: 436,
                height: self.height,
            },
            Some(self.bgra.as_ptr().cast()),
            436 * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
            },
        )?;
        let red = rt.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 1.,
                g: 0.28,
                b: 0.19,
                a: 1.,
            },
            None,
        )?;
        Ok(Card {
            bitmap,
            rows: self.rows,
            height: self.height,
            red,
        })
    }
}

impl Direct2DOverlay {
    pub(crate) fn update_target_card(
        &mut self,
        dir: Option<&Path>,
        revision: u64,
        view: Option<&AffixView>,
    ) -> bool {
        let Some((dir, view)) = dir.zip(view).filter(|(_, v)| {
            self.affix_details && v.rune_summary.is_none() && v.talisman_summary.is_none()
        }) else {
            return false;
        };
        let key = (revision, self.variant_idx, view.target_index);
        let cache = &mut self.target_card;
        let mut redraw = false;
        if cache.key != Some(key) {
            redraw = cache.card.is_some();
            *cache = Cache {
                key: Some(key),
                ..Cache::default()
            };
        }
        if let Some(rx) = &cache.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return redraw,
                Ok(Some(image)) => {
                    cache.card = unsafe { image.upload(&self.d2d_rt) }.ok();
                    redraw = true;
                }
                _ => {
                    cache.stamp = None;
                }
            }
            cache.pending = None;
        }
        if cache
            .checked
            .is_some_and(|t| t.elapsed() < Duration::from_millis(350))
        {
            return redraw;
        }
        cache.checked = Some(Instant::now());
        let path = dir.join(format!("target-{}.card", key.2));
        let Ok(meta) = fs::metadata(&path) else {
            return redraw;
        };
        let Ok(stamp) = meta.modified() else {
            return redraw;
        };
        if cache.stamp == Some(stamp) || meta.len() > 524288 {
            return redraw;
        }
        cache.stamp = Some(stamp);
        let (tx, rx) = mpsc::channel();
        cache.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(fs::read(path).ok().and_then(|bytes| decode(&bytes, key)));
        });
        redraw
    }

    pub(super) unsafe fn draw_target_card(
        &self,
        view: &AffixView,
        feedback: Feedback,
        variant: &crate::build_data::BuildVariant,
    ) -> Option<RectI> {
        if view.rune_summary.is_some() || view.talisman_summary.is_some() {
            return None;
        }
        let card = self.target_card.card.as_ref()?;
        let target = variant.gear_affixes.get(view.target_index)?;
        let preferred = (436 * self.height / 1152).clamp(320, 872);
        let rect = (0..=7).find_map(|step| {
            let w = preferred * (100 - step * 5) / 100;
            if w < 276 {
                return None;
            }
            feedback.details(
                (self.width, self.height),
                (w, 26 + (w * card.height as i32 + 435) / 436),
            )
        })?;
        let left = rect.x as f32;
        let top = rect.y as f32;
        let right = (rect.x + rect.w) as f32;
        let bottom = (rect.y + rect.h) as f32;
        let rt = &self.d2d_rt;
        rt.FillRectangle(
            &D2D_RECT_F {
                left,
                top,
                right,
                bottom: top + 26.,
            },
            &self.brushes.hud_bg,
        );
        let mut heading = format!("攻略目标 · {}", target.slot);
        if view.total > 0 {
            let hits = view.total.saturating_sub(view.unresolved + view.missing.len());
            let state = if view.missing_is_known() { "焦点命中" } else { "已识别" };
            heading.push_str(&format!("    {state} {hits}/{}", view.total));
        }
        rt.DrawText(
            &heading.encode_utf16().collect::<Vec<_>>(),
            &self.hud_font,
            &D2D_RECT_F {
                left: left + 12.,
                top,
                right,
                bottom: top + 26.,
            },
            &self.brushes.text_gold,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        let dst = D2D_RECT_F {
            left,
            top: top + 26.,
            right,
            bottom,
        };
        rt.DrawBitmap(
            &card.bitmap,
            Some(&dst),
            1.,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        let scale = (bottom - dst.top) / card.height as f32;
        for row in &card.rows {
            let brush = match view.target_mark(&target.labels, &row.label, &row.roll) {
                Some(TargetMark::Matched) => &self.brushes.green_ring,
                Some(TargetMark::Below) => &self.brushes.gold_ring,
                Some(TargetMark::Missing) => &card.red,
                None => continue,
            };
            let y = dst.top + row.y as f32 * scale;
            rt.FillRectangle(
                &D2D_RECT_F {
                    left: left + 24. * scale,
                    top: y + 2.,
                    right: left + 29. * scale,
                    bottom: y + row.h as f32 * scale - 2.,
                },
                brush,
            );
        }
        Some(rect)
    }
}
