use crate::affix::{tooltip_crop, AffixFrameTiming, AffixView};
use crate::matcher::RectI;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::time::{Duration, Instant};

const STEP: usize = 2;

pub struct AffixTrace {
    output: File,
    pointer: Option<(i32, i32)>,
    hover: Option<Instant>,
    finished: bool,
    presented_scan: Option<u64>,
    frames: VecDeque<Sample>,
}

struct Sample {
    at: Instant,
    grab_ms: f64,
    left: usize,
    cols: usize,
    rows: usize,
    pixels: Vec<u8>,
    scanner: Option<AffixFrameTiming>,
}

impl AffixTrace {
    pub fn open() -> Option<Self> {
        let path = std::env::var_os("D4_AFFIX_TRACE")?;
        let output = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()?;
        Some(Self {
            output,
            pointer: None,
            hover: None,
            finished: false,
            presented_scan: None,
            frames: VecDeque::with_capacity(48),
        })
    }

    pub fn write(&mut self, value: serde_json::Value) {
        let _ = writeln!(self.output, "{value}");
    }

    pub fn observe_pointer(
        &mut self,
        cursor: (f32, f32),
        size: (usize, usize),
        active: bool,
    ) -> Option<Instant> {
        let point = (cursor.0 as i32, cursor.1 as i32);
        if !active || tooltip_crop(size.0, size.1, point).is_none() {
            self.pointer = None;
            self.hover = None;
            self.frames.clear();
        } else if self.pointer.is_none_or(|(x, y)| {
            (point.0 - x).abs().max((point.1 - y).abs()) > 5
        }) {
            if self.hover.is_some() && !self.finished && !self.frames.is_empty() {
                self.write(serde_json::json!({
                    "event":"hover_without_new_highlight", "point":self.pointer,
                    "scanner_frames":self.frames.iter().filter_map(|f| f.scanner.as_ref()).collect::<Vec<_>>(),
                }));
            }
            // The pointer is used for latency measurement only.
            self.pointer = Some(point);
            self.hover = Some(Instant::now());
            self.frames.clear();
            self.finished = false;
            self.write(serde_json::json!({"event":"hover", "point":[point.0,point.1]}));
        }
        self.hover.filter(|_| !self.finished)
    }

    pub fn capture(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        cursor: (f32, f32),
        grabbed: Option<(Instant, Instant)>,
        scanner: Option<AffixFrameTiming>,
    ) {
        let (Some(hover), Some((began, at))) = (self.hover, grabbed) else {
            return;
        };
        if self.finished || at.saturating_duration_since(hover) > Duration::from_secs(2) {
            return;
        }
        let (width, height) = size;
        let Some(crop) = tooltip_crop(width, height, (cursor.0 as i32, cursor.1 as i32)) else {
            return;
        };
        let left = (crop.x as usize / STEP) * STEP;
        let cols = (crop.w as usize + crop.x as usize - left) / STEP;
        let rows = height / STEP;
        let mut pixels = Vec::with_capacity(rows * cols);
        for row in (0..rows * STEP).step_by(STEP) {
            let start = (row * width + left) * 4;
            for pixel in frame[start..start + cols * STEP * 4].chunks_exact(STEP * 4) {
                pixels.push(pixel[0].max(pixel[1]).max(pixel[2]));
            }
        }
        if self.frames.len() == 48 {
            self.frames.pop_front();
        }
        self.frames.push_back(Sample {
            at,
            grab_ms: millis(at - began),
            left,
            cols,
            rows,
            pixels,
            scanner,
        });
    }

    pub fn dispatch(&mut self, scan: u64, now: Instant) {
        let since_hover = |at: Instant| {
            self.hover
                .map(|hover| millis(at.saturating_duration_since(hover)))
        };
        self.write(serde_json::json!({
            "event":"scan", "scan":scan, "hover_ms":since_hover(now),
            "frame_ms":self.frames.back().and_then(|frame| since_hover(frame.at)),
            "scanner":self.frames.back().and_then(|frame| frame.scanner.as_ref()),
        }));
    }

    pub fn present(
        &mut self,
        scan: u64,
        view: &AffixView,
        draw_start: Instant,
        presented: Instant,
        rss: f64,
    ) {
        let Some(hover) = self.hover else {
            return;
        };
        if self.finished || view.rows.is_empty() || self.presented_scan == Some(scan) {
            return;
        }
        self.presented_scan = Some(scan);
        self.finished = true;
        let since_hover = |at: Instant| millis(at.saturating_duration_since(hover));
        let mut observed = None;
        let mut readable = None;
        if let Some(reference) = self.frames.back() {
            // Track the eventual header and first marked line in earlier captures.
            // A gain below 1 is expected while the tooltip fades in.
            let regions = [
                view.tooltip_header(),
                RectI {
                    w: view.rows[0].w.min(200),
                    ..view.rows[0]
                },
            ];
            let points: Vec<_> = regions
                .into_iter()
                .flat_map(|rect| reference.signals(rect))
                .collect();
            if points.len() >= 20 {
                let mut first_visible = None;
                let mut first_readable = None;
                for sample in self.frames.iter().rev() {
                    let gain = sample.gain(&points);
                    if gain >= 0.35 {
                        first_visible = Some(sample);
                    } else {
                        break;
                    }
                    if gain >= 0.85 && first_readable != Some(false) {
                        readable = Some(since_hover(sample.at));
                        first_readable = Some(true);
                    } else {
                        first_readable = Some(false);
                    }
                }
                observed = first_visible.map(|frame| since_hover(frame.at));
            }
        }
        self.write(serde_json::json!({
            "event":"present", "scan":scan, "slot":view.slot, "rows":view.rows.len(),
            "row_centers":view.rows.iter().map(|r| r.y as f32 + r.h as f32 / 2.0).collect::<Vec<_>>(),
            "ms":since_hover(presented), "draw_ms":millis(presented - draw_start),
            "visible_ms":observed, "readable_ms":readable, "working_set_mib":rss,
            "frames":self.frames.iter().map(|f| [since_hover(f.at), f.grab_ms]).collect::<Vec<_>>(),
            "scanner_frames":self.frames.iter().filter_map(|f| f.scanner.as_ref()).collect::<Vec<_>>(),
        }));
        self.frames.clear();
    }
}

impl Sample {
    fn edge(&self, x: usize, y: usize) -> f64 {
        let col = (x.saturating_sub(self.left)) / STEP;
        let row = y / STEP;
        if x < self.left || col == 0 || col + 1 >= self.cols || row >= self.rows {
            return 0.0;
        }
        let pos = row * self.cols + col;
        let base = (f64::from(self.pixels[pos - 1]) + f64::from(self.pixels[pos + 1])) / 2.0;
        (f64::from(self.pixels[pos]) - base).max(0.0)
    }

    fn signals(&self, rect: RectI) -> Vec<(usize, usize, f64)> {
        let mut points = Vec::new();
        for y in (rect.y.max(0) as usize..(rect.y + rect.h).max(0) as usize).step_by(STEP) {
            for x in (rect.x.max(0) as usize..(rect.x + rect.w).max(0) as usize).step_by(STEP) {
                let edge = self.edge(x, y);
                if edge >= 39.0 {
                    points.push((x, y, edge));
                }
            }
        }
        points
    }

    fn gain(&self, points: &[(usize, usize, f64)]) -> f64 {
        let mut strength = 0.0;
        let mut matched = 0.0;
        for &(x, y, edge) in points {
            matched += self.edge(x, y).min(edge);
            strength += edge;
        }
        matched / strength
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
