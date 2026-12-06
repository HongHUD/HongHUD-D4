use super::{
    draw_selected, gate_cell, match_board, models_for, Alignment, BuildData, BuildVariant, Field, Frame, Gate, Grid, Match, ParagonTracking,
    ParagonView, Portal, RectI, Rotated, SIDE, SIDES,
};
use crate::native_ocr::OcrWorker;
use crate::build_data::ParagonConnection;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

struct NameJob {
    stamp: u64,
    crop: RectI,
    height: i32,
    pixels: Vec<u8>,
}

struct NameReader {
    input: SyncSender<NameJob>,
    output: Receiver<(u64, Option<String>)>,
    running: bool,
    last: Option<(u64, Option<String>, Instant)>,
}

impl NameReader {
    fn new(assets: PathBuf) -> Self {
        let (input, jobs) = mpsc::sync_channel::<NameJob>(1);
        let (results, output) = mpsc::channel();
        thread::spawn(move || {
            let mut worker = None;
            while let Ok(job) = jobs.recv() {
                if worker.is_none() {
                    worker = OcrWorker::start(&assets).ok();
                }
                let result = worker.as_mut().and_then(|ocr| {
                    ocr.read_crop(job.crop, job.height as usize, &job.pixels)
                        .ok()
                });
                if result.is_none() {
                    worker = None;
                }
                let text = result.flatten().map(|result| {
                    result
                        .lines
                        .into_iter()
                        .map(|line| line.text)
                        .collect::<String>()
                });
                if results.send((job.stamp, text)).is_err() {
                    break;
                }
            }
        });
        Self {
            input,
            output,
            running: false,
            last: None,
        }
    }

    fn title(&mut self, frame: &Frame<'_>, crop: RectI) -> Option<&str> {
        let mut stamp = DefaultHasher::new();
        for y in crop.y..crop.y + crop.h {
            for x in crop.x..crop.x + crop.w {
                let (r, g, b) = frame.rgb(x as usize, y as usize);
                (r.min(g).min(b) > 121.0).hash(&mut stamp);
            }
        }
        let stamp = stamp.finish();
        if let Ok((key, text)) = self.output.try_recv() {
            self.last = Some((key, text, Instant::now()));
            self.running = false;
        }
        let recent = self.last.as_ref().is_some_and(|(key, text, time)| {
            *key == stamp && (text.is_some() || time.elapsed() < Duration::from_secs(1))
        });
        if !self.running && !recent {
            let mut pixels = Vec::with_capacity((crop.w * crop.h * 4) as usize);
            for y in crop.y..crop.y + crop.h {
                let start = (y as usize * frame.width + crop.x as usize) * 4;
                pixels.extend_from_slice(&frame.pixels[start..start + crop.w as usize * 4]);
            }
            self.running = self
                .input
                .try_send(NameJob {
                    stamp,
                    crop,
                    height: frame.height as i32,
                    pixels,
                })
                .is_ok();
        }
        self.last
            .as_ref()
            .filter(|(key, _, _)| *key == stamp)?
            .1
            .as_deref()
    }
}

fn title_matches(text: &str, name: &str) -> bool {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let name: String = name.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(suffix) = text.strip_prefix(&name) else {
        return false;
    };
    suffix.is_empty()
        || suffix.split_once('/').is_some_and(|(index, total)| {
            !index.is_empty()
                && !total.is_empty()
                && index
                    .bytes()
                    .chain(total.bytes())
                    .all(|c| c.is_ascii_digit())
        })
}

// Node tooltips use two long metal rails and a flat, dark text area. Look for
// both rails at the same height before masking any of the underlying grid.
fn hover_card(frame: &Frame<'_>, cursor: (f32, f32)) -> Option<RectI> {
    let h = frame.height as i32;
    let w = frame.width as i32;
    let (cx, cy) = (cursor.0 as i32, cursor.1 as i32);
    let step = (h / 160).max(2);
    let offset = (h / 280).max(2);
    let rail = |x: i32, y: i32, side: i32| {
        let (r, g, b) = frame.rgb(x as usize, y as usize);
        let (a, c, d) = frame.rgb((x + side * offset) as usize, y as usize);
        g > 44.0 && g >= r - 2.0 && (g - b).abs() < 23.0 && g - a.max(c).max(d) > 18.0
    };
    let left = (cx - h * 7 / 10).max(offset);
    let right = (cx + h * 7 / 10).min(w - offset - 1);
    let top = (cy - h * 6 / 10).max(4 * step);
    let bottom = (cy + h * 6 / 10).min(h - 4 * step);
    for y in (top..bottom).step_by((4 * step) as usize) {
        let strong = |x, side| rail(x, y, side) && (-3..=3).filter(|i| rail(x, y + i * step, side)).count() >= 6;
        let lefts: Vec<_> = (left..right).step_by(2).filter(|&x| strong(x, -1)).collect();
        if lefts.is_empty() { continue; }
        for r in (left..right).step_by(2).filter(|&x| strong(x, 1)) {
            for &l in &lefts {
                let width = r - l;
                if !(h * 35 / 100..=h * 52 / 100).contains(&width) { continue; }
                let flat_rows = (-2..=2).filter(|i| {
                    let level = |j| {
                        let (rr, gg, bb) = frame.rgb((l + width * j / 14) as usize, (y + i * step) as usize);
                        rr.max(gg).max(bb) as i32
                    };
                    let base = level(2);
                    (19..=65).contains(&base) && (3..=12).filter(|&j| (level(j) - base).abs() <= 6).count() >= 8
                }).count();
                if flat_rows < 3 { continue; }
                let end = |dir: i32| {
                    let mut pos = y;
                    let mut last = pos;
                    while pos > step && pos < h - step && (pos - last).abs() <= 3 * step {
                        if (-1..=1).any(|dx| rail((l + dx).clamp(offset, w-offset-1), pos, -1))
                            && (-1..=1).any(|dx| rail((r + dx).clamp(offset, w-offset-1), pos, 1)) { last = pos; }
                        pos += dir * step;
                    }
                    last
                };
                let (t, b) = (end(-1), end(1));
                if b - t >= h / 14 {
                    // The action footer has a separate frame below the description.
                    // Follow its neutral horizontal metal edge across the card.
                    let limit = (b + h / 10).min(h - offset - 1);
                    let footer = (b + 2 * step..=limit).rev().find(|&y| {
                        (1..=20).filter(|j| {
                            let x = (l + width * j / 21) as usize;
                            let (r, g, blue) = frame.rgb(x, y as usize);
                            let (_, below, _) = frame.rgb(x, (y + offset) as usize);
                            g >= 32.0 && r <= g + 10.0 && (g - blue).abs() < 24.0 && g - below > 10.0
                        }).count() >= 16
                    }).unwrap_or(b);
                    return Some(RectI { x: l-offset, y: t-step, w: width+2*offset, h: footer-t+2*step });
                }
            }
        }
    }
    None
}

#[derive(Clone, Copy)]
enum Modal {
    Picker {
        name: RectI,
        preview: RectI,
        controller: bool,
    },
    Preview {
        rotate: RectI,
        attach: Option<RectI>,
    },
}

fn area(x: f32, y: f32, w: f32, h: f32) -> RectI {
    RectI {
        x: (x - w * 0.5).round() as i32,
        y: (y - h * 0.5).round() as i32,
        w: w.round() as i32,
        h: h.round() as i32,
    }
}

fn modal(frame: &Frame<'_>, field: Field) -> Option<Modal> {
    let (w, h) = (frame.width as f32, frame.height as f32);
    if w < h * 1.2 {
        return None;
    }
    let button = |x, y| area(x, y, h * 0.118, h * 0.034);
    let red = |x: f32, y: f32| {
        let count = [-0.047, -0.040, 0.040, 0.047]
            .into_iter()
            .flat_map(|dx| [-0.008, 0.0, 0.008].into_iter().map(move |dy| (dx, dy)))
            .filter(|(dx, dy)| {
                let (r, g, b) =
                    frame.rgb((x + dx * h).round() as usize, (y + dy * h).round() as usize);
                r > 60.0 && r - g.max(b) > 33.0
            })
            .count();
        count
    };
    let picker_title = w - h * 0.306;
    let light_header = [-0.22, -0.18, -0.12, 0.12, 0.18, 0.22]
        .into_iter()
        .filter(|dx| {
            let (r, g, b) = frame.rgb(
                (picker_title + dx * h).round() as usize,
                (h * 0.113).round() as usize,
            );
            r.min(g).min(b) > 141.0
        })
        .count()
        >= 5;
    let picker_preview = w - h * 0.376;
    let picker_close = w - h * 0.238;
    if light_header {
        // Controller prompts have small colored Y and B badges instead of button backgrounds.
        let badge = |offset: f32, yellow: bool| {
            [-0.004, 0.0, 0.004].into_iter().flat_map(|dx| {
                [-0.004, 0.0, 0.004].into_iter().map(move |dy| (dx, dy))
            }).filter(|(dx, dy)| {
                let (r, g, b) = frame.rgb((w - h * (offset + dx)) as usize, (h * (0.875 + dy)) as usize);
                if yellow { r > 135.0 && g > 95.0 && g - b > 50.0 }
                else { r > 130.0 && r - g.max(b) > 70.0 }
            }).count() >= 5
        };
        let controller = badge(0.377, true) && badge(0.281, false);
        if controller || (red(picker_preview, h * 0.872) >= 7 && red(picker_close, h * 0.872) >= 7) {
            return Some(Modal::Picker {
                name: area(picker_title, h * 0.368, h * 0.35, h * 0.057),
                preview: if controller { area(w - h * 0.356, h * 0.875, h * 0.074, h * 0.031) }
                         else { button(picker_preview, h * 0.872) },
                controller,
            });
        }
    }
    if !field.full {
        return None;
    }
    let x = w * 0.5;
    let y = h * 0.972;
    let preview_title = (-45..=45)
        .step_by(3)
        .flat_map(|dx| (-7..=7).step_by(2).map(move |dy| (dx, dy)))
        .filter(|(dx, dy)| {
            let (r, g, b) = frame.rgb(
                (x + *dx as f32 * h / 1000.0).round() as usize,
                (h * 0.120 + *dy as f32 * h / 1000.0).round() as usize,
            );
            r.min(g).min(b) >= 135.0
        })
        .count()
        >= 25;
    if !preview_title {
        return None;
    }
    if red(x - h * 0.137, y) >= 8 && red(x, y) >= 8 && red(x + h * 0.137, y) >= 8 {
        Some(Modal::Preview {
            rotate: button(x, y),
            attach: Some(button(x - h * 0.137, y)),
        })
    } else if red(x - h * 0.069, y) >= 8 && red(x + h * 0.069, y) >= 8 {
        Some(Modal::Preview {
            rotate: button(x - h * 0.069, y),
            attach: None,
        })
    } else {
        None
    }
}

// The controller centers the selected gate on screen. Identify the board behind
// that gate with the picker panel excluded from the lattice samples.
fn controller_portal(frame: &Frame<'_>, mut field: Field, build: &BuildData, variant: &BuildVariant) -> Option<Portal> {
    let (cx, cy) = (frame.width as f32 * 0.5, frame.height as f32 * 0.5);
    field.clip.w = (frame.width as f32 - frame.height as f32 * 0.60) as i32 - field.clip.x;
    if field.clip.w <= 0 || !field.covers(cx, cy, frame) { return None; }
    let mut grid = frame.grid(field)?;
    let col = ((cx - grid.x) / grid.pitch).round() as i32;
    let row = ((cy - grid.y) / grid.pitch).round() as i32;
    let (x, y) = grid.point(col, row);
    if (x - cx).hypot(y - cy) > grid.pitch * 0.4 { return None; }
    // The menu dims the node interiors; their circular rims remain visible.
    for i in 0..grid.cells.len() {
        let (x, y) = grid.point((i % grid.cols) as i32, (i / grid.cols) as i32);
        if let Some(cell) = &mut grid.cells[i] {
            if frame.shows_rim(x, y, grid.pitch, false, field) {
                cell.presence = 1.0;
            }
        }
    }
    let models = models_for(build);
    let mut candidates = variant.paragon.iter().filter_map(|child| {
        let link = child.connection.as_ref()?;
        let side = SIDES.iter().position(|direction| *direction == link.direction)?;
        let (gx, gy) = gate_cell(side);
        let parent = variant.paragon.iter().find(|b| b.id == link.parent)?;
        let found = match_board(&grid, &models, col - gx, row - gy)?;
        (found.board.id == parent.id && found.board.rotation == parent.rotation).then(|| Portal {
            target: child.id.clone(), side, x, y, pitch: grid.pitch,
        })
    });
    let portal = candidates.next()?;
    candidates.next().is_none().then_some(portal)
}

fn border(
    frame: &Frame<'_>,
    field: Field,
    position: f32,
    along: f32,
    pitch: f32,
    vertical: bool,
) -> bool {
    let mut visible = 0;
    let mut pale = 0;
    for slot in (1..20).filter(|&i| i != 10) {
        let axis = along + slot as f32 * pitch;
        let sample = |p| if vertical { (p, axis) } else { (axis, p) };
        let (x, y) = sample(position);
        if !field.covers(x, y, frame) {
            continue;
        }
        visible += 1;
        let reach = (pitch * 0.12).ceil() as i32;
        if (-reach..=reach).any(|shift| {
            let (x, y) = sample(position + shift as f32);
            if !field.covers(x, y, frame) {
                return false;
            }
            let (r, g, b) = frame.rgb(x.round() as usize, y.round() as usize);
            r.min(g).min(b) > 68.0 && r.max(g).max(b) - r.min(g).min(b) < 23.0
        }) {
            pale += 1;
        }
    }
    visible >= 7 && pale * 3 >= visible * 2
}

fn preview_field(frame: &Frame<'_>) -> Field {
    let h = frame.height as f32;
    Field {
        full: false,
        clip: RectI {
            x: (h * 0.01) as i32,
            y: (h * 0.07) as i32,
            w: frame.width as i32 - (h * 0.02) as i32,
            h: (h * 0.87) as i32,
        },
    }
}

fn preview_model<'a>(
    frame: &Frame<'_>,
    models: &'a [Rotated<'a>],
) -> Option<(&'a Rotated<'a>, f32, f32, f32)> {
    let h = frame.height as f32;
    let field = preview_field(frame);
    let pitch = h * 0.03132;
    let centered = (
        frame.width as f32 * 0.5 - pitch * 10.0,
        h * 0.499 - pitch * 10.0,
    );
    let white_frame = |x, y, pitch| {
        [-0.5, 20.5]
            .into_iter()
            .any(|edge| border(frame, field, x + edge * pitch, y, pitch, true))
            && [-0.5, 20.5]
                .into_iter()
                .any(|edge| border(frame, field, y + edge * pitch, x, pitch, false))
    };
    let compare = |grid: &Grid, origins: &[(i32, i32)]| {
        let mut best: Option<(f32, &Rotated<'_>, i32, i32)> = None;
        let mut second = f32::NEG_INFINITY;
        for &(col, row) in origins {
            for model in models {
                if let Some(score) = grid.score_board(col, row, model, true) {
                    if best.is_none_or(|(high, ..)| score > high) {
                        if let Some((high, ..)) = best {
                            second = high;
                        }
                        best = Some((score, model, col, row));
                    } else {
                        second = second.max(score);
                    }
                }
            }
        }
        let (_, model, col, row) = best.filter(|(score, ..)| score - second > 0.11)?;
        let (x, y) = grid.point(col, row);
        Some((model, x, y, grid.pitch))
    };
    let sample_board = |x, y, pitch| {
        let grid = Grid {
            x,
            y,
            pitch,
            cols: SIDE,
            rows: SIDE,
            cells: (0..SIDE * SIDE)
                .map(|i| {
                    frame.cell(
                        x + (i % SIDE) as f32 * pitch,
                        y + (i / SIDE) as f32 * pitch,
                        pitch,
                        field,
                    )
                })
                .collect(),
        };
        compare(&grid, &[(0, 0)])
    };
    let (x, y) = centered;
    // The preview can be panned by a few cells while keeping its original
    // zoom. Fit the pale frame itself before relying on the node periodicity.
    let find_edge = |vertical: bool, expected: f32, along: f32| {
        let step = (h * 0.0035).round().max(2.0) as i32;
        let reach = (h * 0.17) as i32;
        let score = |position: i32| {
            (-12..=12)
                .filter(|i| {
                    let axis = (along + *i as f32 * h * 0.015).round() as i32;
                    let point = |offset| {
                        if vertical {
                            (position + offset, axis)
                        } else {
                            (axis, position + offset)
                        }
                    };
                    let read = |offset| {
                        let (x, y) = point(offset);
                        field
                            .covers(x as f32, y as f32, frame)
                            .then(|| frame.rgb(x as usize, y as usize))
                    };
                    let (Some((r, g, b)), Some(before), Some(after)) =
                        (read(0), read(-step), read(step))
                    else {
                        return false;
                    };
                    let gray = r.min(g).min(b);
                    let low = |(r, g, b): (f32, f32, f32)| r.min(g).min(b);
                    gray > 62.0
                        && r.max(g).max(b) - gray < 22.0
                        && gray - low(before).min(low(after)) >= 9.0
                })
                .count()
        };
        let expected = expected.round() as i32;
        (expected - reach..=expected + reach)
            .map(|pos| (score(pos), pos))
            .filter(|&(strength, _)| strength >= 16)
            .max_by_key(|&(strength, pos)| (strength, -(pos - expected).abs()))
            .map(|(_, pos)| pos as f32)
    };
    let cx = frame.width as f32 * 0.5;
    let cy = h * 0.499;
    let half = pitch * SIDE as f32 * 0.5;
    if let (Some(left), Some(right), Some(top), Some(bottom)) = (
        find_edge(true, cx - half, cy),
        find_edge(true, cx + half, cy),
        find_edge(false, cy - half, cx),
        find_edge(false, cy + half, cx),
    ) {
        let (width, height) = (right - left, bottom - top);
        let pitch = (width + height) / (SIDE as f32 * 2.0);
        if (width - height).abs() < h * 0.018 && (h * 0.028..=h * 0.045).contains(&pitch) {
            if let Some(board) = sample_board(left + pitch * 0.5, top + pitch * 0.5, pitch) {
                return Some(board);
            }
        }
    }
    if white_frame(x, y, pitch) {
        if let Some(board) = sample_board(x, y, pitch) {
            return Some(board);
        }
    }
    let grid = frame.grid(field)?;
    let range = |count: usize| 3 - SIDE as i32..=count as i32 - 3;
    let mut origins = Vec::new();
    for row in range(grid.rows) {
        for col in range(grid.cols) {
            let (x, y) = grid.point(col, row);
            if white_frame(x, y, grid.pitch) {
                origins.push((col, row));
            }
        }
    }
    compare(&grid, &origins)
}

fn preview_parent_matches(
    frame: &Frame<'_>,
    mut field: Field,
    models: &[Rotated<'_>],
    variant: &BuildVariant,
    link: &ParagonConnection,
    (x, y, pitch): (f32, f32, f32),
) -> bool {
    // The preview does not show the ordinary board footer. The extra row
    // above its buttons can distinguish otherwise similar entry patterns.
    if field.full {
        field.clip.h = (frame.height as f32 * 0.946).round() as i32 - field.clip.y;
    }
    let Some(parent) = variant.paragon.iter().find(|board| board.id == link.parent) else {
        return false;
    };
    let [dx, dy] = link.direction;
    let x = x - dx as f32 * SIDE as f32 * pitch;
    let y = y - dy as f32 * SIDE as f32 * pitch;
    let grid = Grid {
        x,
        y,
        pitch,
        cols: SIDE,
        rows: SIDE,
        cells: (0..SIDE * SIDE)
            .map(|i| {
                frame.cell(
                    x + (i % SIDE) as f32 * pitch,
                    y + (i / SIDE) as f32 * pitch,
                    pitch,
                    field,
                )
            })
            .collect(),
    };
    let required = models
        .iter()
        .find(|m| m.id == parent.id && m.rotation == parent.rotation);
    let Some((required, score)) =
        required.and_then(|m| grid.score(0, 0, m).map(|score| (m, score)))
    else {
        return false;
    };
    models.iter().all(|m| {
        std::ptr::eq(m, required) || grid.score(0, 0, m).is_none_or(|rival| score - rival > 0.12)
    })
}

pub struct ParagonGuide {
    tracking: ParagonTracking,
    left_pressed: bool,
    refund_pressed: bool,
    reader: Option<NameReader>,
    last_portals: Vec<Portal>,
    last_cursor: (f32, f32),
    source: Option<Portal>,
    modal_open: bool,
    missing_since: Option<Instant>,
    portals_seen: Option<Instant>,
    next_controller_scan: Option<Instant>,
    preview_control: Option<RectI>,
}

impl ParagonGuide {
    pub fn new(data: &Path) -> Self {
        Self {
            tracking: ParagonTracking::default(),
            left_pressed: false,
            refund_pressed: false,
            reader: Some(NameReader::new(data.join("assets/ocr"))),
            last_portals: Vec::new(),
            last_cursor: (0.0, 0.0),
            source: None,
            modal_open: false,
            missing_since: None,
            portals_seen: None,
            next_controller_scan: None,
            preview_control: None,
        }
    }

    pub fn clear(&mut self) {
        self.tracking.clear();
        self.left_pressed = false;
        self.refund_pressed = false;
        self.clear_modal();
    }

    fn clear_modal(&mut self) {
        self.last_portals.clear();
        self.source = None;
        self.modal_open = false;
        self.missing_since = None;
        self.portals_seen = None;
        self.next_controller_scan = None;
        self.preview_control = None;
    }

    pub fn needs_update(&self) -> bool {
        self.reader.as_ref().is_some_and(|reader| reader.running)
            || self.tracking.settle_at.is_some_and(|time| Instant::now() >= time)
    }

    pub fn fading(&mut self, cursor: (f32, f32)) -> bool {
        self.preview_control.is_some_and(|rect| {
            let (x, y) = cursor;
            x >= rect.x as f32
                && x < (rect.x + rect.w) as f32
                && y >= rect.y as f32
                && y < (rect.y + rect.h) as f32
        }) && self
            .missing_since
            .get_or_insert_with(Instant::now)
            .elapsed()
            < Duration::from_secs(2)
    }

    pub fn modal_field(frame: &Frame<'_>) -> Option<Field> {
        if frame.width < 300
            || frame.height < 220
            || frame.pixels.len() != frame.width * frame.height * 4
        {
            return None;
        }
        let field = Field {
            full: true,
            clip: RectI {
                x: (frame.height as f32 * 0.364).round() as i32,
                y: (frame.height as f32 * 0.070).round() as i32,
                w: (frame.width as f32 * 0.992 - frame.height as f32 * 0.364).round() as i32,
                h: (frame.height as f32 * 0.871).round() as i32,
            },
        };
        modal(frame, field).map(|_| field)
    }

    pub fn set_composited(&mut self, composited: bool) {
        self.tracking.composited = composited;
    }

    pub fn refresh_display(&mut self, view: &mut ParagonView, cursor: (f32, f32), down: bool) -> bool {
        self.tracking.refresh_display(view, cursor, down, Instant::now())
    }

    pub fn update(
        &mut self,
        frame: &Frame<'_>,
        field: Field,
        build: &BuildData,
        variant: &BuildVariant,
        confirmed: bool,
        cursor: (f32, f32),
        left_pressed: bool,
    ) -> ParagonView {
        if !confirmed || !build.paragon_catalog_complete || !variant.paragon_topology_complete {
            self.clear();
            return ParagonView {
                clip: field.clip,
                needs_class_confirmation: !confirmed && !variant.paragon.is_empty(),
                ..ParagonView::default()
            };
        }
        if left_pressed && !self.left_pressed {
            let (w, h) = (frame.width as f32, frame.height as f32);
            let x = if field.full { w * 0.5 } else { w - h * 0.319 };
            self.refund_pressed = (cursor.0 - x).abs() <= h * 0.092
                && (cursor.1 - h * 0.972).abs() <= h * 0.027;
        }
        self.left_pressed = left_pressed;
        let Some(mode) = modal(frame, field) else {
            if self.fading(cursor) {
                return ParagonView {
                    clip: field.clip,
                    ..ParagonView::default()
                };
            }
            if self.refund_pressed {
                self.tracking.clear();
                self.clear_modal();
                self.refund_pressed = left_pressed;
                if left_pressed {
                    return ParagonView { clip: field.clip, ..ParagonView::default() };
                }
            }
            let mut result = self.tracking.view(frame, field, build, variant, confirmed, (cursor, left_pressed));
            result.hover_rect = (!result.marks.is_empty()).then(|| hover_card(frame, cursor)).flatten();
            let portal_expired = self
                .portals_seen
                .is_none_or(|time| time.elapsed() >= Duration::from_secs(2));
            if self.modal_open || portal_expired || !result.portals.is_empty() {
                self.clear_modal();
                self.last_portals.clone_from(&result.portals);
                if !self.last_portals.is_empty() {
                    self.portals_seen = Some(Instant::now());
                }
            }
            self.last_cursor = cursor;
            return result;
        };
        self.missing_since = None;
        let mut result = ParagonView {
            clip: field.clip,
            ..ParagonView::default()
        };
        if !self.modal_open {
            self.tracking.clear();
            self.modal_open = true;
            if let Modal::Picker { controller: false, .. } = mode {
                let source = |(x, y): (f32, f32)| {
                    self.last_portals
                        .iter()
                        .find(|gate| (gate.x - x).hypot(gate.y - y) < gate.pitch * 0.54)
                };
                self.source = source(cursor).or_else(|| source(self.last_cursor)).cloned();
            }
        }
        if matches!(mode, Modal::Picker { controller: true, .. }) && self.source.is_none()
            && self.next_controller_scan.is_none_or(|time| Instant::now() >= time)
        {
            self.source = controller_portal(frame, field, build, variant);
            self.next_controller_scan = Some(Instant::now() + Duration::from_millis(250));
        }
        self.preview_control = match mode {
            Modal::Picker { preview, .. } => Some(preview),
            Modal::Preview { .. } => None,
        };
        let target = self.source.as_ref().and_then(|source| {
            variant
                .paragon
                .iter()
                .find(|board| board.id == source.target)
        });
        match mode {
            Modal::Picker {
                name: title,
                preview,
                controller,
            } => {
                let Some(target) = target else {
                    result.instruction = Some("从配装高亮的关口打开选盘".into());
                    return result;
                };
                let name = &build.paragon_boards[&target.id].name;
                let matches = self
                    .reader
                    .as_mut()
                    .and_then(|reader| reader.title(frame, title))
                    .is_some_and(|text| title_matches(text, name));
                if matches {
                    result.controls.extend([title, preview]);
                    result.instruction = Some(if controller { format!("已选中「{name}」，按 Y 预览") }
                        else { format!("已选中「{name}」，点击预览") });
                } else {
                    result.instruction = Some(format!("切换面板，选择「{name}」"));
                }
            }
            Modal::Preview { rotate, attach } => {
                let models = models_for(build);
                let Some((model, x, y, pitch)) = preview_model(frame, &models) else {
                    result.instruction = Some("等待识别预览盘面，请露出盘边并移开节点提示".into());
                    return result;
                };
                if let Some(target) = target.filter(|target| model.id != target.id) {
                    result.instruction = Some(format!(
                        "当前是「{}」，请选择「{name}」",
                        build.paragon_boards[model.id].name,
                        name = build.paragon_boards[&target.id].name,
                    ));
                    return result;
                }
                let Some(target) =
                    target.or_else(|| variant.paragon.iter().find(|board| board.id == model.id))
                else {
                    result.instruction = Some(format!(
                        "「{}」不在当前配装中",
                        build.paragon_boards[model.id].name
                    ));
                    return result;
                };
                let name = &build.paragon_boards[&target.id].name;
                let turns = (target.rotation + 4 - model.rotation) % 4;
                if turns == 0 {
                    let preview_field = preview_field(frame);
                    result.clip = preview_field.clip;
                    let alignment = Alignment { x, y, step_x: pitch, step_y: pitch };
                    let matched = Match { x: 0, y: 0, board: model, score: 0.0 };
                    draw_selected(frame, preview_field, target, &matched, &alignment, &mut result.marks,
                        |_, _, _, _| None);
                    result.hover_rect = hover_card(frame, cursor);
                }
                let Some(link) = &target.connection else {
                    return result;
                };
                let Some(side) = SIDES.iter().position(|&side| side == link.direction) else {
                    return result;
                };
                let [dx, dy] = SIDES[side];
                let (gx, gy) = gate_cell((side + 2) % SIDES.len());
                let parent = frame.gate(
                    (x + (gx - dx) as f32 * pitch, y + (gy - dy) as f32 * pitch),
                    pitch,
                    field,
                );
                if !matches!(parent, Gate::Active | Gate::Inactive) {
                    result.instruction = Some(format!("「{name}」已识别，等待确认预览接门"));
                    return result;
                }
                if turns > 0 {
                    result.controls.push(rotate);
                    result.instruction = Some(format!("「{name}」再点 {turns} 次「旋转面板」"));
                } else if let Some(attach) = attach.filter(|_| parent == Gate::Active) {
                    let verified = self
                        .source
                        .as_ref()
                        .is_some_and(|source| source.side == side)
                        || preview_parent_matches(
                            frame,
                            field,
                            &models,
                            variant,
                            link,
                            (x, y, pitch),
                        );
                    if verified {
                        result.controls.push(attach);
                        result.instruction =
                            Some(format!("「{name}」方向和接门一致，点击「附接面板」"));
                    } else {
                        result.instruction =
                            Some(format!("「{name}」方向正确，拖动预览露出相邻盘以确认接入"));
                    }
                } else {
                    result.instruction = Some(format!("「{name}」方向正确，先解锁连接关口"));
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_picker_requires_both_action_badges_and_the_panel_header() {
        let (w, h) = (1280usize, 720usize);
        let mut pixels = vec![0; w * h * 4];
        let panel = w as f32 - h as f32 * 0.306;
        let picker = |pixels: &[u8]| {
            let frame = Frame { pixels, width: w, height: h };
            ParagonGuide::modal_field(&frame).and_then(|field| modal(&frame, field))
        };
        for (x, y, half_width, color) in [
            (panel, h as f32 * 0.113, 170, [200, 200, 200]),
            (w as f32 - h as f32 * 0.377, h as f32 * 0.875, 5, [63, 188, 237]),
            (w as f32 - h as f32 * 0.281, h as f32 * 0.875, 5, [55, 48, 224]),
        ] {
            assert!(picker(&pixels).is_none());
            for row in y as usize - 5..=y as usize + 5 {
                for col in x as usize - half_width..=x as usize + half_width {
                    let i = (row * w + col) * 4;
                    pixels[i..i + 3].copy_from_slice(&color);
                }
            }
        }
        assert!(matches!(picker(&pixels), Some(Modal::Picker { controller: true, .. })));
    }

    // Replay a matching controller picker and fully visible, correctly rotated preview.
    // Supply the session selection.json, both screenshots and the packaged OCR runtime.
    #[test]
    #[ignore = "requires D4_PARAGON_SELECTION, D4_PARAGON_PICKER and D4_PARAGON_PREVIEW captures and onnxruntime.dll next to the test executable"]
    fn replay_controller_picker_and_preview() {
        let path = |key| PathBuf::from(std::env::var_os(key).unwrap());
        let selection: crate::desktop_session::Selection = serde_json::from_slice(
            &std::fs::read(path("D4_PARAGON_SELECTION")).unwrap()
        ).unwrap();
        let build = &selection.build;
        let variant = &build.variants[selection.variant];
        let data = Path::new("../data");
        let _equipment_worker = OcrWorker::start(&data.join("assets/ocr")).unwrap();
        let mut guide = ParagonGuide::new(data);
        for capture in ["D4_PARAGON_PICKER", "D4_PARAGON_PREVIEW"] {
            let mut img = image::open(path(capture)).unwrap().to_rgba8();
            for p in img.pixels_mut() { p.0.swap(0, 2); }
            let frame = Frame { pixels: img.as_raw(), width: img.width() as usize, height: img.height() as usize };
            let class = crate::character_class::ClassFrame::new(frame.pixels, frame.width, frame.height).unwrap();
            let Some(super::super::CharacterTab::Paragon(field)) = crate::page(&frame, class)
                else { panic!("expected paragon tab in {capture}"); };
            let update = |g: &mut ParagonGuide, v: &BuildVariant| g.update(&frame, field, build, v, true, (0.0, 0.0), false);
            let mut view = update(&mut guide, variant);
            match modal(&frame, field).unwrap() {
                Modal::Picker { name, preview, controller } => {
                    assert!(controller);
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while guide.needs_update() && Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(15));
                        view = update(&mut guide, variant);
                    }
                    assert_eq!(view.controls, [name, preview]);
                }
                Modal::Preview { rotate, .. } => {
                    let id = &guide.source.as_ref().expect("picker gate").target;
                    let index = variant.paragon.iter().position(|b| &b.id == id).unwrap();
                    assert_eq!(view.visible_marks(frame.width as i32, frame.height as i32).count(),
                        variant.paragon[index].selected.len());
                    // The guide nodes are also available when entering the preview directly.
                    guide.clear();
                    let direct = update(&mut guide, variant);
                    assert!(direct.marks == view.marks);
                    let mut turned = variant.clone();
                    turned.paragon[index].rotation = (turned.paragon[index].rotation + 1) % 4;
                    let wrong = update(&mut guide, &turned);
                    assert!(wrong.marks.is_empty());
                    assert_eq!(wrong.controls, [rotate]);
                }
            }
        }
    }

    #[test]
    fn tooltip_requires_two_matching_rails_and_a_flat_panel() {
        let (width, height) = (1024, 576);
        let mut pixels = vec![10; width * height * 4];
        for y in 140..275 {
            for x in 300..=570 {
                let value = if x <= 302 || x >= 568 { 82 } else { 36 };
                let i = (y * width + x) * 4;
                pixels[i..i + 3].fill(value);
            }
        }
        let find = |p: &[u8]| hover_card(&Frame { pixels: p, width, height }, (590.0, 290.0));
        let card = find(&pixels).expect("tooltip");
        assert!(card.x <= 302 && card.x + card.w >= 568);
        assert!(card.y <= 145 && card.y + card.h >= 270);
        for x in 302..568 {
            let i = (306 * width + x) * 4;
            pixels[i..i + 3].fill(72);
        }
        let with_footer = find(&pixels).unwrap();
        assert!(with_footer.y + with_footer.h >= 306);
        for y in 140..275 {
            for x in 568..=570 {
                let i = (y * width + x) * 4;
                pixels[i..i + 3].fill(36);
            }
        }
        assert!(find(&pixels).is_none());
    }

    #[test]
    fn reads_the_board_name_independently_of_its_list_position() {
        assert!(title_matches("战争使者 2/7", "战争使者"));
        assert!(title_matches("战争使者4/9", "战争使者"));
        assert!(!title_matches("武器大师 2/7", "战争使者"));
        assert!(!title_matches("战争使者额外 2/7", "战争使者"));
    }
}
