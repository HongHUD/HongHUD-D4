//! At most one identity search per stationary skill tree. A result from
//! before a drag, resize, page switch or capture loss cannot be published.
use super::CharacterClass;
use crate::{
    background::Background,
    matcher,
    paragon::Frame,
    scene::Scene,
};
use std::hash::{DefaultHasher, Hasher};

struct Canvas {
    scene: Scene,
    size: (usize, usize),
    clip: matcher::RectI,
    stamp: [u8; 512],
}

impl Canvas {
    pub(super) fn capture(frame: &Frame<'_>, scene: Scene) -> Option<Self> {
        if !crate::ui_layout::valid(frame) {
            return None;
        }
        let clip = match scene {
            Scene::Paragon(field) => field.clip,
            Scene::SkillTree(view) => matcher::tree_clip(frame, view)?,
            _ => return None,
        };
        if clip.x < 0
            || clip.y < 0
            || clip.w <= 0
            || clip.h <= 0
            || clip.x.checked_add(clip.w)? > frame.width as i32
            || clip.y.checked_add(clip.h)? > frame.height as i32
        {
            return None;
        }
        Some(Self {
            scene,
            size: (frame.width, frame.height),
            clip,
            stamp: frame.panel_stamp(clip),
        })
    }

    fn same_view(&self, scene: Scene, frame: &Frame<'_>) -> bool {
        self.scene == scene && self.size == (frame.width, frame.height)
    }

    fn changed(&self, other: &Self) -> bool {
        self.scene != other.scene
            || self.size != other.size
            || self.clip != other.clip
            || self
                .stamp
                .iter()
                .zip(&other.stamp)
                .filter(|(a, b)| a.abs_diff(**b) > 14)
                .nth(24)
                .is_some()
    }
}

/// Only computed at interruption and on the first fresh frame afterwards.
/// Two classes can share a board and differ in just one small crest between
/// the 512 motion samples. Check every pixel of the clip for a fast resume.
#[derive(PartialEq, Eq)]
pub(super) struct PausedCanvas {
    scene: Scene,
    size: (usize, usize),
    fingerprint: u64,
}

impl PausedCanvas {
    pub(super) fn capture(frame: &Frame<'_>, scene: Scene) -> Option<Self> {
        let Canvas {
            size, clip, stamp, ..
        } = Canvas::capture(frame, scene)?;
        // Reject featureless or fully covered canvases, even if identical.
        crate::ui_layout::correlation(&stamp, &stamp)?;
        let mut hash = DefaultHasher::new();
        for y in clip.y..clip.y + clip.h {
            let start = (y as usize * frame.width + clip.x as usize) * 4;
            hash.write(&frame.pixels[start..start + clip.w as usize * 4]);
        }
        Some(Self {
            scene,
            size,
            fingerprint: hash.finish(),
        })
    }

    pub(super) fn resumes(&self, frame: &Frame<'_>, scene: Scene) -> bool {
        self.scene == scene
            && self.size == (frame.width, frame.height)
            && Self::capture(frame, scene).as_ref() == Some(self)
    }
}

/// Keep only the patches that actually identified the class. A small crest
/// can change between motion samples while an older search is in flight.
struct Patch {
    center: (f32, f32),
    size: f32,
    pixels: [u8; 144],
}

impl Patch {
    fn sample(frame: &Frame<'_>, (x, y): (f32, f32), size: f32) -> [u8; 144] {
        let offset = |i: usize| (i as f32 - 5.5) * size / 12.;
        std::array::from_fn(|i| {
            let u = (x + offset(i % 12)) as i32;
            let v = (y + offset(i / 12)) as i32;
            if u < 0 || v < 0 || u >= frame.width as i32 || v >= frame.height as i32 {
                return 0;
            }
            let p = &frame.pixels[4 * (v as usize * frame.width + u as usize)..];
            ((3 * p[2] as u16 + 6 * p[1] as u16 + p[0] as u16) / 10) as u8
        })
    }

    fn unchanged(&self, frame: &Frame<'_>) -> bool {
        let pixels = Self::sample(frame, self.center, self.size);
        self.pixels == pixels
            || crate::ui_layout::correlation(&self.pixels, &pixels)
                .is_some_and(|score| score >= 0.94)
    }
}

pub(crate) struct PanelMatch {
    pub(crate) hero: CharacterClass,
    patches: Vec<Patch>,
}

impl PanelMatch {
    pub(crate) fn new(
        hero: CharacterClass,
        frame: &Frame<'_>,
        marks: impl IntoIterator<Item = ((f32, f32), f32)>,
    ) -> Self {
        let patches = marks
            .into_iter()
            .map(|(center, size)| Patch {
                center,
                size,
                pixels: Patch::sample(frame, center, size),
            })
            .collect();
        Self { hero, patches }
    }

    pub(crate) fn still_visible(&self, frame: &Frame<'_>) -> bool {
        !self.patches.is_empty() && self.patches.iter().all(|p| p.unchanged(frame))
    }
}

#[derive(Default)]
pub(crate) struct PanelReader {
    worker: Option<Background<Option<PanelMatch>>>,
    source: Option<Canvas>,
}
impl PanelReader {
    pub(crate) fn clear(&mut self) {
        if self.source.take().is_some() {
            if let Some(w) = &mut self.worker {
                w.invalidate();
            }
        }
    }
    fn poll(&mut self, frame: &Frame<'_>) -> Option<CharacterClass> {
        let result = self.worker.as_mut()?.poll()??;
        if result.still_visible(frame) {
            return Some(result.hero);
        }
        self.clear();
        None
    }

    pub(crate) fn observe(
        &mut self,
        frame: &Frame<'_>,
        scene: Scene,
        fresh: bool,
    ) -> Option<CharacterClass> {
        // A board may restore an already known class via PausedCanvas, but
        // must never start a search or accept a late skill-tree result.
        let Scene::SkillTree(view) = scene else {
            self.clear();
            return None;
        };
        // Cached WGC pixels are identical. A pending job can finish while the
        // canvas is stationary, but it must not trigger another stamp or search.
        if !fresh
            && self
                .source
                .as_ref()
                .is_some_and(|previous| previous.same_view(scene, frame))
        {
            return self.poll(frame);
        }
        let Some(canvas) = Canvas::capture(frame, scene) else {
            self.clear();
            return None;
        };
        if self
            .source
            .as_ref()
            .is_some_and(|before| before.changed(&canvas))
        {
            self.clear();
        }
        if self.worker.is_none() {
            self.worker = Background::new("panel-class").ok();
        }
        if let Some(hero) = self.poll(frame) {
            return Some(hero);
        }
        let worker = self.worker.as_mut()?;
        if self.source.is_none() && worker.ready() {
            self.source = Some(canvas);
            let (width, height, pixels) = (frame.width, frame.height, frame.pixels.to_vec());
            worker.submit(move |ticket| {
                let frame = Frame {
                    pixels: &pixels,
                    width,
                    height,
                };
                matcher::identify_class(&frame, view, || ticket.cancelled())
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matcher::ViewKind;
    use std::time::{Duration, Instant};
    #[test]
    fn board_does_not_create_a_class_worker() {
        for file in ["paragon/eternal-zoom.png", "paragon/root.jpg"] {
            let mut img = image::open(std::path::Path::new("../../test/fixtures").join(file))
                .unwrap().into_rgba8();
            for p in img.pixels_mut() {
                p.0.swap(0, 2);
            }
            let f = Frame {
                pixels: img.as_raw(), width: img.width() as usize, height: img.height() as usize,
            };
            let class = crate::character_class::ClassFrame::new(f.pixels, f.width, f.height).unwrap();
            let scene = crate::scene::classify(&f, class);
            assert!(matches!(scene, Scene::Paragon(_)), "{file}");
            let mut reader = PanelReader::default();
            assert!(reader.observe(&f, scene, true).is_none());
            assert!(reader.worker.is_none() && reader.source.is_none());
        }
    }

    #[test]
    fn closing_a_tree_cancels_even_a_ready_answer_and_stationary_pixels_can_restart() {
        let mut img = image::RgbaImage::new(2560, 1440);
        let mut crop = image::open("../../test/fixtures/skill-pair-full.webp")
            .unwrap()
            .to_rgba8();
        for p in crop.pixels_mut() {
            p.0.swap(0, 2);
        }
        image::imageops::replace(&mut img, &crop, 1600, 0);
        let f = Frame {
            pixels: img.as_raw(),
            width: 2560,
            height: 1440,
        };
        let mut reader = PanelReader::default();
        let scene = Scene::SkillTree(ViewKind::Fullscreen);
        assert!(reader.observe(&f, scene, true).is_none());
        assert!(reader.source.is_some());
        assert!(reader.observe(&f, Scene::Idle, true).is_none());
        assert!(reader.source.is_none());
        let limit = Instant::now() + Duration::from_secs(12);
        loop {
            if let Some(hero) = reader.observe(&f, scene, false) {
                assert_eq!(hero, CharacterClass::Barbarian);
                break;
            }
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(4));
        }
        assert_eq!(reader.observe(&f, scene, false), None);
        assert!(reader.worker.as_ref().unwrap().ready());
    }
}
