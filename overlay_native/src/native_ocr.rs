use crate::affix::{OcrLine, OcrResponse};
use crate::matcher::RectI;
use ort::{environment::Environment, session::Session, value::Tensor};
use std::{error::Error, path::Path, sync::Mutex};
use unicode_normalization::UnicodeNormalization;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
pub(crate) struct OcrWorker {
    detector: Session,
    recognizer: Session,
    alphabet: Vec<String>,
}

impl OcrWorker {
    pub(crate) fn start(assets: &Path) -> Result<Self> {
        // Equipment and paragon OCR run on different threads; ORT allows
        // only one environment per process. Each worker keeps its own sessions.
        static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);
        let environment = {
            let mut shared = ENVIRONMENT.lock().map_err(|_| "OCR environment lock poisoned")?;
            if let Some(env) = shared.as_ref() {
                env.clone()
            } else {
                let dll = std::env::current_exe()?.with_file_name("onnxruntime.dll");
                let env = ort::init_from(dll)?.build()?;
                *shared = Some(env.clone());
                env
            }
        };
        let mut options = Session::builder(&environment)?
            .with_intra_threads(4)?
            .with_inter_threads(1)?
            .with_intra_op_spinning(false)?
            .with_inter_op_spinning(false)?;
        let dictionary = std::fs::read_to_string(assets.join("tiny_dict.txt"))?;
        Ok(Self {
            detector: options
                .clone()
                .commit_from_file(assets.join("tiny_det.onnx"))?,
            recognizer: options.commit_from_file(assets.join("tiny_rec.onnx"))?,
            alphabet: std::iter::once(String::new())
                .chain(dictionary.lines().map(str::to_owned))
                .chain(std::iter::once(" ".into()))
                .collect(),
        })
    }

    pub(crate) fn read_crop(
        &mut self,
        crop: RectI,
        screen_height: usize,
        pixels: &[u8],
    ) -> Result<Option<OcrResponse>> {
        let (w, h) = (usize::try_from(crop.w)?, usize::try_from(crop.h)?);
        if w == 0 || h == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(pixels.len())
        {
            return Err("invalid OCR crop".into());
        }
        let (dw, dh) = (((w + 16) / 32).max(1) * 32, ((h + 16) / 32).max(1) * 32);
        let mut buffer = vec![0.; 3 * dw * dh];
        let whole = RectI {
            x: 0,
            y: 0,
            w: crop.w,
            h: crop.h,
        };
        sample(pixels, w, whole, dw, dh, dw, &mut buffer, true);
        let input = Tensor::from_array(([1, 3, dh, dw], buffer))?;
        let output = self.detector.run(ort::inputs![input])?;
        let (shape, map) = output[0].try_extract_tensor::<f32>()?;
        if shape.as_ref() != [1, 1, dh as i64, dw as i64] {
            return Err("unexpected detector shape".into());
        }
        let mut boxes = text_regions(map, dw, dh, w, h);
        drop(output);
        let mut lines = Vec::new();
        let mut lower = Vec::new();
        if boxes.len() >= 24 && screen_height > 0 {
            let split = (h as f32 * 0.63) as i32;
            let upper = boxes.iter().filter(|r| r.y < split).count();
            if upper >= 10 && boxes.len() - upper >= 6 {
                (boxes, lower) = boxes.into_iter().partition(|r| r.y < split);
            }
        }
        self.read_rows(pixels, w, &mut boxes, &mut lines)?;
        if !lower.is_empty() && !has_footer(&lines, screen_height) {
            self.read_rows(pixels, w, &mut lower, &mut lines)?;
        }
        lines.sort_by_key(|line| (line.y, line.x));
        Ok(Some(OcrResponse {
            lines,
            timing: None,
        }))
    }

    fn read_rows(
        &mut self,
        pixels: &[u8],
        w: usize,
        boxes: &mut [RectI],
        lines: &mut Vec<OcrLine>,
    ) -> Result<()> {
        boxes.sort_by(|a, b| (a.w * b.h).cmp(&(b.w * a.h)));
        for group in boxes.chunks(6) {
            let widths: Vec<_> = group
                .iter()
                .map(|r| ((48 * r.w + r.h - 1) / r.h).clamp(1, 3200) as usize)
                .collect();
            let stride = (*widths.last().unwrap()).max(320);
            let mut batch = vec![0.; group.len() * 3 * 48 * stride];
            for ((rect, width), dst) in group
                .iter()
                .zip(widths)
                .zip(batch.chunks_mut(3 * 48 * stride))
            {
                sample(pixels, w, *rect, width, 48, stride, dst, false);
            }
            let input = Tensor::from_array(([group.len(), 3, 48, stride], batch))?;
            let results = self.recognizer.run(ort::inputs![input])?;
            let (shape, scores) = results[0].try_extract_tensor::<f32>()?;
            if shape.len() != 3
                || shape[0] != group.len() as i64
                || shape[2] != self.alphabet.len() as i64
            {
                return Err("recognition model/dictionary mismatch".into());
            }
            for (rect, seq) in group
                .iter()
                .zip(scores.chunks_exact(shape[1] as usize * self.alphabet.len()))
            {
                let mut text = String::new();
                let mut prev = 0;
                for row in seq.chunks_exact(self.alphabet.len()) {
                    let best = argmax(row);
                    if best != 0 && best != prev {
                        text.push_str(&self.alphabet[best]);
                    }
                    prev = best;
                }
                if !text.trim().is_empty() {
                    lines.push(OcrLine {
                        text: text.nfkc().collect(),
                        x: rect.x,
                        y: rect.y,
                        w: rect.w,
                        h: rect.h,
                    });
                }
            }
        }
        Ok(())
    }
}

fn has_footer(lines: &[OcrLine], height: usize) -> bool {
    let mut powers = lines.iter().filter(|row| {
        let s: String = row.text.chars().filter(|c| !c.is_whitespace()).collect();
        s.strip_suffix("物品强度")
            .is_some_and(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit()))
    });
    let Some(power) = powers.next() else {
        return false;
    };
    if powers.next().is_some() {
        return false;
    }
    let scale = height as f32 / 1152.;
    lines.iter().any(|r| {
        r.y < power.y
            && ((power.y - r.y) as f32) < 37. * scale
            && ((r.x - power.x).abs() as f32) < 18. * scale
            && ["先祖", "传奇", "暗金", "神话", "稀有", "魔法", "普通"]
                .iter()
                .any(|name| r.text.contains(name))
    }) && lines.iter().any(|r| {
        r.y > power.y + power.h.max((80. * scale) as i32)
            && r.x >= power.x - 8
            && r.x <= power.x + (height as f32 * 0.34) as i32
            && matches!(
                r.text
                    .chars()
                    .filter(|c| c.is_alphabetic())
                    .collect::<String>()
                    .as_str(),
                "装备时损失属性" | "需要等级" | "空插槽" | "账号绑定" | "出售价格" | "耐久度"
            )
    })
}

// SSE2 is part of the Windows x64 baseline. Keep the first maximum for CTC ties.
fn argmax(row: &[f32]) -> usize {
    use std::arch::x86_64::*;
    let end = row.len() / 4 * 4;
    unsafe {
        let mut v = _mm_set1_ps(f32::NEG_INFINITY);
        for i in (0..end).step_by(4) {
            v = _mm_max_ps(v, _mm_loadu_ps(row.as_ptr().add(i)));
        }
        let mut lanes = [0.; 4];
        _mm_storeu_ps(lanes.as_mut_ptr(), v);
        let max = lanes
            .iter()
            .chain(&row[end..])
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let m = _mm_set1_ps(max);
        for i in (0..end).step_by(4) {
            let bits = _mm_movemask_ps(_mm_cmpeq_ps(_mm_loadu_ps(row.as_ptr().add(i)), m));
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
        }
        end + row[end..].iter().position(|&x| x == max).unwrap_or(0)
    }
}

// The game renders horizontal text. Keep its native BGR channel order and use
// pixel-centred bilinear sampling for both detector and recognizer tensors.
fn sample(
    src: &[u8],
    pitch: usize,
    rect: RectI,
    width: usize,
    height: usize,
    stride: usize,
    dst: &mut [f32],
    detector: bool,
) {
    let axis = |size: i32, n: usize, i: usize| {
        let p = ((i as f32 + 0.5) * size as f32 / n as f32 - 0.5).clamp(0., (size - 1) as f32);
        (
            p as usize,
            (p as usize + 1).min(size as usize - 1),
            p.fract(),
        )
    };
    let xs: Vec<_> = (0..width).map(|x| axis(rect.w, width, x)).collect();
    for y in 0..height {
        let (a, b, fy) = axis(rect.h, height, y);
        for (x, &(l, r, fx)) in xs.iter().enumerate() {
            let offset = |sy, sx| ((rect.y as usize + sy) * pitch + rect.x as usize + sx) * 4;
            for c in 0..3usize {
                let v = |sy: usize, sx: usize| f32::from(src[offset(sy, sx) + c]);
                let top = v(a, l) + (v(a, r) - v(a, l)) * fx;
                let bottom = v(b, l) + (v(b, r) - v(b, l)) * fx;
                let byte = (top + (bottom - top) * fy).round();
                dst[(c * height + y) * stride + x] = if detector {
                    (byte / 255. - [0.485, 0.456, 0.406][c]) / [0.229, 0.224, 0.225][c]
                } else {
                    byte * (2. / 255.) - 1.
                };
            }
        }
    }
}

fn text_regions(map: &[f32], w: usize, h: usize, ow: usize, oh: usize) -> Vec<RectI> {
    let mut mask: Vec<_> = map.iter().map(|&v| v > 0.3).collect();
    let mut queue = Vec::new();
    let mut boxes = Vec::new();
    for seed in 0..map.len() {
        if !mask[seed] {
            continue;
        }
        mask[seed] = false;
        queue.push(seed);
        let (mut l, mut r, mut t, mut b) = (seed % w, seed % w, seed / w, seed / w);
        while let Some(i) = queue.pop() {
            let (x, y) = (i % w, i / w);
            l = l.min(x);
            r = r.max(x);
            t = t.min(y);
            b = b.max(y);
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = yy * w + xx;
                    if mask[j] {
                        mask[j] = false;
                        queue.push(j);
                    }
                }
            }
        }
        if r - l < 3 || b - t < 3 {
            continue;
        }
        let score: f32 = (t..=b)
            .map(|y| map[y * w + l..=y * w + r].iter().sum::<f32>())
            .sum();
        if score < 0.6 * ((b - t + 1) * (r - l + 1)) as f32 {
            continue;
        }
        let (bw, bh) = ((r - l) as f32, (b - t) as f32);
        let pad = 0.75 * bw * bh / (bw + bh);
        let coord = |v: f32, dim: usize, orig: usize| {
            (v * orig as f32 / dim as f32)
                .clamp(0., (orig - 1) as f32)
                .round() as i32
        };
        let x = coord(l as f32 - pad, w, ow);
        let y = coord(t as f32 - pad, h, oh);
        let right = coord(r as f32 + pad, w, ow);
        let bottom = coord(b as f32 + pad, h, oh);
        if right > x && bottom > y {
            boxes.push(RectI {
                x,
                y,
                w: right - x + 1,
                h: bottom - y + 1,
            });
        }
    }
    boxes
}
