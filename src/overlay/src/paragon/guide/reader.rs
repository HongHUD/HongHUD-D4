//! Single-flight title OCR. A changed title invalidates the pending generation
//! while leaving its reply to drain before the next submission.
use super::{Frame, RectI};
use crate::native_ocr::OcrWorker;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

pub(super) struct NameJob {
    pub(super) generation: u64,
    crop: RectI,
    height: i32,
    pixels: Vec<u8>,
}

// Keep the original OCR input as the reference. Tiny fluctuations must not
// accumulate across frames until a different title is accepted as the old one.
struct TitleStamp {
    size: (usize, usize),
    crop: RectI,
    board: String,
    controller: bool,
    levels: Vec<u8>,
}

impl TitleStamp {
    fn levels<'a>(frame: &'a Frame<'_>, crop: RectI) -> impl Iterator<Item = u8> + 'a {
        (crop.y..crop.y + crop.h).flat_map(move |y| {
            let i = (y as usize * frame.width + crop.x as usize) * 4;
            frame.pixels[i..i + crop.w as usize * 4].chunks_exact(4)
                .map(|p| p[0].max(p[1]).max(p[2]))
        })
    }

    fn agrees(&self, frame: &Frame<'_>, crop: RectI, board: &str, controller: bool) -> bool {
        self.size == (frame.width, frame.height) && self.crop == crop
            && self.board == board && self.controller == controller
            && Self::levels(frame, crop).zip(&self.levels)
                .filter(|&(now, &old)| (now > 121) != (old > 121) && now.abs_diff(old) > 12)
                .take(3).count() < 3
    }
}

pub(super) struct NameReader {
    input: SyncSender<NameJob>,
    output: Receiver<(u64, Option<String>)>,
    generation: u64,
    stamp: Option<TitleStamp>,
    pub(super) running: bool,
    changed: bool,
    pub(super) last: Option<(Option<String>, Instant)>,
}

impl NameReader {
    pub(super) fn new(assets: PathBuf) -> Self {
        let (input, jobs) = mpsc::sync_channel::<NameJob>(1);
        let (results, output) = mpsc::sync_channel(1);
        thread::spawn(move || {
            crate::background::lower_priority();
            let mut worker = None;
            while let Ok(job) = jobs.recv() {
                if worker.is_none() {
                    worker = OcrWorker::start_paragon(&assets).ok();
                }
                let result = worker.as_mut().and_then(|ocr| {
                    ocr.read_crop(job.crop, job.height as usize, &job.pixels, false)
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
                        .collect::<Vec<_>>().join("
")
                });
                if results.send((job.generation, text)).is_err() {
                    break;
                }
            }
        });
        Self::with_channels(input, output)
    }

    pub(super) fn with_channels(input: SyncSender<NameJob>, output: Receiver<(u64, Option<String>)>) -> Self {
        Self { input, output, generation: 0, stamp: None, running: false, changed: false, last: None }
    }

    pub(super) fn invalidate(&mut self) {
        if self.stamp.take().is_some() {
            self.generation = self.generation.wrapping_add(1);
        }
        self.last = None;
        self.changed = false;
        // Keep the single flight occupied until its reply has actually drained.
    }

    pub(super) fn poll(&mut self) {
        if !self.running { return; }
        match self.output.try_recv() {
            Ok((generation, text)) => {
                self.running = false;
                if generation == self.generation {
                    self.last = Some((text, Instant::now()));
                }
                // If the title changed during OCR, wake once to submit the current
                // title even when WGC has stopped supplying new frames.
                self.changed = self.stamp.is_some();
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.running = false;
                self.invalidate();
            }
        }
    }

    fn retry_due(&self) -> bool {
        self.last.as_ref().is_some_and(|(text, time)| {
            text.is_none() && time.elapsed() >= Duration::from_secs(1)
        })
    }

    pub(super) fn needs_update(&self) -> bool {
        self.changed || self.retry_due()
    }

    pub(super) fn title(&mut self, frame: &Frame<'_>, crop: RectI, board: &str, controller: bool) -> Option<&str> {
        if !self.stamp.as_ref().is_some_and(|s| s.agrees(frame, crop, board, controller)) {
            self.invalidate();
            self.stamp = Some(TitleStamp {
                size: (frame.width, frame.height), crop, board: board.to_owned(), controller,
                levels: TitleStamp::levels(frame, crop).collect(),
            });
        }
        self.changed = false;
        if !self.running && (self.last.is_none() || self.retry_due()) {
            self.last = None;
            let mut pixels = Vec::with_capacity((crop.w * crop.h * 4) as usize);
            for y in crop.y..crop.y + crop.h {
                let start = (y as usize * frame.width + crop.x as usize) * 4;
                pixels.extend_from_slice(&frame.pixels[start..start + crop.w as usize * 4]);
            }
            self.running = self
                .input
                .try_send(NameJob {
                    generation: self.generation,
                    crop,
                    height: frame.height as i32,
                    pixels,
                })
                .is_ok();
        }
        self.last.as_ref()?.0.as_deref()
    }
}

pub(super) fn title_matches(text: &str, name: &str) -> bool {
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
