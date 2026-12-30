//! A single lazy inference session shared by mutually exclusive non-item
//! panels. Never enqueue an unbounded series of crops or block presentation.
use crate::{
    affix::OcrLine, background::Background, matcher::RectI, native_ocr::OcrWorker, paragon::Frame,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub(crate) struct Engine {
    assets: PathBuf,
    worker: Mutex<Option<OcrWorker>>,
}
impl Engine {
    pub fn new(data: &Path) -> Arc<Self> {
        Arc::new(Self {
            assets: data.join("assets/ocr"),
            worker: Mutex::new(None),
        })
    }
}
#[derive(Default)]
pub(crate) struct Reader {
    background: Option<Background<Option<Vec<OcrLine>>>>,
}
impl Reader {
    pub fn clear(&mut self) {
        if let Some(bg) = &mut self.background {
            bg.invalidate();
        }
    }
    pub fn poll(&mut self) -> Option<Option<Vec<OcrLine>>> {
        self.background.as_mut()?.poll()
    }
    pub fn submit(&mut self, engine: &Arc<Engine>, f: &Frame<'_>, rect: RectI) -> bool {
        if rect.x < 0
            || rect.y < 0
            || rect.w <= 0
            || rect.h <= 0
            || rect.x.saturating_add(rect.w) > f.width as i32
            || rect.y.saturating_add(rect.h) > f.height as i32
            || !crate::ui_layout::valid(f)
        {
            return false;
        }
        self.submit_crop(engine, rect, f.height, || copy(f, rect))
    }

    pub(crate) fn submit_crop(
        &mut self,
        engine: &Arc<Engine>,
        rect: RectI,
        height: usize,
        pixels: impl FnOnce() -> Vec<u8>,
    ) -> bool {
        if self.background.is_none() {
            self.background = Background::new("panel-text").ok();
        }
        let Some(bg) = &mut self.background else {
            return false;
        };
        if !bg.ready() {
            return false;
        }
        let engine = Arc::clone(engine);
        let data = pixels();
        bg.submit(move |ticket| {
            let mut guard = engine.worker.lock().ok()?;
            if ticket.cancelled() {
                return None;
            }
            if guard.is_none() {
                *guard = OcrWorker::start_paragon(&engine.assets).ok();
            }
            if ticket.cancelled() {
                return None;
            }
            let response = guard
                .as_mut()?
                .read_cancellable(rect, height, &data, false, false, &|| ticket.cancelled())
                .ok()??;
            Some(response.lines)
        });
        true
    }
}
pub(crate) fn copy(f: &Frame<'_>, rect: RectI) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((rect.w * rect.h * 4) as usize);
    for row in rect.y..rect.y + rect.h {
        let i = (row as usize * f.width + rect.x as usize) * 4;
        pixels.extend_from_slice(&f.pixels[i..i + rect.w as usize * 4]);
    }
    pixels
}
