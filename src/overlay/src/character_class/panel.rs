//! At most one cold identity search per stationary canvas. A result from
//! before a drag, resize, page switch or capture loss cannot be published.
use super::CharacterClass;
use crate::{
    background::Background,
    matcher,
    paragon::{self, Frame, ParagonGuide},
    scene::Scene,
};

#[derive(Default)]
pub(crate) struct PanelReader {
    worker: Option<Background<Option<CharacterClass>>>,
    source: Option<(Scene, [u8; 512])>,
}
impl PanelReader {
    pub(crate) fn clear(&mut self) {
        if self.source.take().is_some() {
            if let Some(w) = &mut self.worker {
                w.invalidate();
            }
        }
    }
    pub(crate) fn observe(&mut self, frame: &Frame<'_>, scene: Scene) -> Option<CharacterClass> {
        let clip = match scene {
            Scene::Paragon(field) => Some(field.clip),
            Scene::SkillTree(view) => matcher::tree_clip(frame, view),
            _ => None,
        };
        let Some(clip) = clip.filter(|c| {
            c.x >= 0
                && c.y >= 0
                && c.w > 0
                && c.h > 0
                && c.x + c.w <= frame.width as i32
                && c.y + c.h <= frame.height as i32
        }) else {
            self.clear();
            return None;
        };
        let stamp = frame.panel_stamp(clip);
        if self.source.is_some_and(|(before, old)| {
            before != scene
                || old
                    .into_iter()
                    .zip(stamp)
                    .filter(|(a, b)| a.abs_diff(*b) > 14)
                    .count()
                    >= 25
        }) {
            self.clear();
        }
        if self.worker.is_none() {
            self.worker = Background::new("panel-class").ok();
        }
        let worker = self.worker.as_mut()?;
        if let Some(answer) = worker.poll() {
            return answer;
        }
        if self.source.is_none()
            && worker.ready()
            && (!matches!(scene, Scene::Paragon(_)) || ParagonGuide::modal_field(frame).is_none())
        {
            self.source = Some((scene, stamp));
            let (width, height, pixels) = (frame.width, frame.height, frame.pixels.to_vec());
            worker.submit(move |ticket| {
                let frame = Frame {
                    pixels: &pixels,
                    width,
                    height,
                };
                match scene {
                    Scene::Paragon(field) => paragon::identify_class(&frame, field),
                    Scene::SkillTree(view) => {
                        matcher::identify_class(&frame, view, || ticket.cancelled())
                    }
                    _ => None,
                }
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
        assert!(reader.observe(&f, scene).is_none());
        assert!(reader.source.is_some());
        assert!(reader.observe(&f, Scene::Idle).is_none());
        assert!(reader.source.is_none());
        let limit = Instant::now() + Duration::from_secs(12);
        loop {
            if let Some(hero) = reader.observe(&f, scene) {
                assert_eq!(hero, CharacterClass::Barbarian);
                break;
            }
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(4));
        }
        assert_eq!(reader.observe(&f, scene), None);
        assert!(reader.worker.as_ref().unwrap().ready());
    }
}
