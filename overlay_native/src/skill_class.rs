//! Identify a character from the actual action bar, independently of the
//! selected build. This does not establish the contents of the other slots.
use super::{icon_at, templates, RimFrame, Template};
use crate::character_class::CharacterClass;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Vote {
    NoIcon,
    Skill(CharacterClass),
    Conflict,
}

struct Catalog {
    items: Vec<Template>,
    owners: HashMap<u32, CharacterClass>,
}

fn catalog() -> Option<&'static Catalog> {
    static CACHE: OnceLock<Option<Catalog>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            use CharacterClass::*;
            let mut items = Vec::new();
            let mut owners = HashMap::new();
            for class in [
                Barbarian,
                Druid,
                Necromancer,
                Rogue,
                Sorcerer,
                Spiritborn,
                Paladin,
                Warlock,
            ] {
                let group = templates(class.id())?;
                if group.is_empty() {
                    return None;
                }
                for t in group {
                    // Do not let identical ids share a score and lose the
                    // runner-up margin. A duplicate bitmap with different ids
                    // cannot win the margin either.
                    if owners.insert(t.icon, class).is_some() {
                        return None;
                    }
                    items.push(Template {
                        icon: t.icon,
                        pixels: t.pixels,
                    });
                }
            }
            Some(Catalog { items, owners })
        })
        .as_ref()
}

#[derive(Default)]
struct Slot {
    pixels: Vec<u8>,
    owner: Option<CharacterClass>,
}

impl Slot {
    fn read(&mut self, frame: &RimFrame<'_>, x: f32) -> Option<CharacterClass> {
        let center = x.round() as usize;
        let green = |x: usize, y| frame.pixels[4 * (y * frame.width + x) + 1];
        // Verify the top rail and the three alternating bottom strokes of
        // this particular key. A tooltip may hide all five other keys.
        if [center - 12, center, center + 12]
            .into_iter()
            .filter(|&sx| {
                let lower = green(sx, 1377);
                green(sx, 1290).saturating_sub(green(sx, 1295)) >= 24
                    && green(sx, 1376).saturating_sub(lower) >= 18
                    && green(sx, 1378).saturating_sub(lower) >= 18
                    && green(sx, 1380).saturating_sub(green(sx, 1382)) >= 18
            })
            .count()
            < 2
        {
            return None;
        }
        // Exact comparisons cover every sample used by icon_at, including
        // the nine search offsets. This cache never substitutes for a frame.
        let rows = || {
            (1306..1376).map(|y| {
                let start = 4 * (y * frame.width + center - 35);
                &frame.pixels[start..start + 70 * 4]
            })
        };
        if !self.pixels.chunks_exact(70 * 4).eq(rows()) {
            let db = catalog()?;
            self.owner = icon_at(frame, &db.items, x, 1340.625, 65.)
                .and_then(|icon| db.owners.get(&icon).copied());
            self.pixels.clear();
            self.pixels.reserve(70 * 70 * 4);
            for row in rows() {
                self.pixels.extend_from_slice(row);
            }
        }
        self.owner
    }
}

#[derive(Default)]
pub(crate) struct Reader([Slot; 6]);

impl Reader {
    pub(crate) fn read(&mut self, pixels: &[u8], width: usize, height: usize) -> Vote {
        // Confirmed centered Simplified Chinese mouse layout only. Other
        // layouts keep the existing weapon-slot and resource detectors.
        if (width, height, pixels.len()) != (2560, 1440, 2560 * 1440 * 4) {
            return Vote::NoIcon;
        }
        let f = RimFrame {
            pixels,
            width,
            height,
        };
        let mut vote = Vote::NoIcon;
        for (i, slot) in self.0.iter_mut().enumerate() {
            let x = 1280. + (i as f32 - 2.5) * 67.35 * 1.25;
            if let Some(class) = slot.read(&f, x) {
                if vote != Vote::NoIcon && vote != Vote::Skill(class) {
                    return Vote::Conflict;
                }
                vote = Vote::Skill(class);
            }
        }
        vote
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_class::{ClassFrame, ClassTracker};
    use std::time::{Duration, Instant};
    use CharacterClass::*;

    fn image(name: &str) -> Vec<u8> {
        let mut img = image::open(format!("tests/fixtures/{name}"))
            .unwrap()
            .into_rgba8();
        assert_eq!(img.dimensions(), (2560, 1440));
        for p in img.pixels_mut() {
            p.0.swap(0, 2);
        }
        img.into_raw()
    }
    fn read(r: &mut Reader, img: &[u8]) -> Vote {
        r.read(img, 2560, 1440)
    }
    fn slot(i: usize) -> usize {
        1070 + i * 84
    }
    fn isolate(src: &[u8], i: usize) -> Vec<u8> {
        let mut dst = vec![0; src.len()];
        for y in 1289..1383 {
            let a = (y * 2560 + slot(i) - 36) * 4;
            dst[a..a + 72 * 4].copy_from_slice(&src[a..a + 72 * 4]);
        }
        dst
    }

    #[test]
    fn one_real_icon_identifies_the_character_without_reading_the_build() {
        let mut r = Reader::default();
        let now = Instant::now();
        for file in [
            "class/seasonal-assign.png",
            "class/eternal-assign.png",
            "class/eternal-tree-start.png",
            "class/eternal-tree-pan.png",
        ] {
            let original = image(file);
            assert_eq!(read(&mut r, &original), Vote::Skill(Barbarian), "{file}");
            for i in 0..6 {
                let mut img = isolate(&original, i);
                assert_eq!(read(&mut r, &img), Vote::Skill(Barbarian), "{file} {i}");
                let frame = ClassFrame::new(&img, 2560, 1440).unwrap();
                assert!(frame.hud_center().is_none());
                let mut t = ClassTracker::default();
                t.update(frame, now, false);
                assert_eq!(t.confirmed(), None);
                t.update(frame, now + Duration::from_millis(110), false);
                assert_eq!(t.confirmed(), Some(Barbarian));
                t.update(frame, now + Duration::from_millis(115), true);
                assert_eq!(t.confirmed(), None);
                img[1376 * 2560 * 4..].fill(0);
                assert_eq!(read(&mut r, &img), Vote::NoIcon);
                let mut img = isolate(&original, i);
                img[1305 * 2560 * 4..1376 * 2560 * 4].fill(0);
                assert_eq!(read(&mut r, &img), Vote::NoIcon);
            }
        }
        assert_eq!(r.read(&[], 2560, 1440), Vote::NoIcon);
        assert_eq!(r.read(&[], 1024, 576), Vote::NoIcon);
    }

    // Normalized catalog images are a synthetic test of ownership and the
    // ambiguity threshold. Never count them as in-game samples.
    fn paint(dst: &mut [u8], slot: usize, a: &Template, b: &Template) {
        let cx = 1280. + (slot as f32 - 2.5) * 67.35 * 1.25;
        for y in 1306..1376 {
            for x in cx as usize - 34..=cx as usize + 34 {
                let u = (((x as f32 + 0.5 - cx) * 16. / 65. + 8.) as usize).min(15);
                let v = (((y as f32 + 0.5 - 1340.625) * 16. / 65. + 8.) as usize).min(15);
                let j = 16 * v + u;
                let grey = (123. + (a.pixels[j] + b.pixels[j]) * 230.) as u8;
                let p = 4 * (y * 2560 + x);
                dst[p..p + 3].fill(grey);
            }
        }
    }

    #[test]
    fn every_template_has_one_owner_and_conflicting_slots_do_not_vote() {
        let db = catalog().unwrap();
        assert_eq!(db.items.len(), 194);
        let original = image("class/seasonal-assign.png");
        let mut dst = isolate(&original, 0);
        let mut reader = Reader::default();
        for t in &db.items {
            paint(&mut dst, 0, t, t);
            assert_eq!(
                read(&mut reader, &dst),
                Vote::Skill(db.owners[&t.icon]),
                "icon {}",
                t.icon
            );
        }
        let foreign = templates("Sorcerer").unwrap().first().unwrap();
        let mut mixed = original.clone();
        paint(&mut mixed, 0, foreign, foreign);
        assert_eq!(read(&mut reader, &mixed), Vote::Conflict);
        assert_eq!(read(&mut reader, &original), Vote::Skill(Barbarian));

        let (mut best, mut pair) = (0., None);
        for a in templates("Warlock").unwrap() {
            for b in templates("Rogue").unwrap() {
                let score = a
                    .pixels
                    .iter()
                    .zip(&b.pixels)
                    .map(|(x, y)| x * y)
                    .sum::<f32>();
                if score > best {
                    best = score;
                    pair = Some((a, b));
                }
            }
        }
        assert!(best > 0.76);
        let (a, b) = pair.unwrap();
        paint(&mut dst, 0, a, b);
        assert_eq!(read(&mut reader, &dst), Vote::NoIcon);
    }

    #[test]
    fn real_tree_can_start_cold_with_a_hidden_resource_orb() {
        use crate::matcher::ViewKind;
        use crate::paragon::Frame;
        use crate::scene::{classify, Scene};
        for file in ["class/eternal-tree-start.png", "class/eternal-tree-pan.png"] {
            let data = image(file);
            let f = ClassFrame::new(&data, 2560, 1440).unwrap();
            assert_eq!(
                classify(
                    &Frame {
                        pixels: &data,
                        width: 2560,
                        height: 1440
                    },
                    f
                ),
                Scene::SkillTree(ViewKind::Panel)
            );
            let mut t = ClassTracker::default();
            let now = Instant::now();
            for ms in [0, 50, 120] {
                t.update(f, now + Duration::from_millis(ms), false);
                assert_eq!(t.confirmed(), (ms >= 100).then_some(Barbarian));
            }
        }
    }

    #[test]
    #[ignore = "release measurement, real WGC frames with one and six slots"]
    fn class_cost() {
        use std::hint::black_box;
        let full = image("class/seasonal-assign.png");
        let single = isolate(&full, 4);
        let negative = image("realms/realm-season-map.png");
        let mut reader = Reader::default();
        let started = Instant::now();
        assert_eq!(read(&mut reader, &full), Vote::Skill(Barbarian));
        println!(
            "first frame including catalog {} us",
            started.elapsed().as_micros()
        );
        for (name, frame, reset, expected) in [
            ("all icons", &full, true, Vote::Skill(Barbarian)),
            ("one icon", &single, true, Vote::Skill(Barbarian)),
            ("static", &full, false, Vote::Skill(Barbarian)),
            ("no bar", &negative, false, Vote::NoIcon),
        ] {
            let mut samples = vec![];
            assert_eq!(read(&mut reader, frame), expected);
            for _ in 0..100 {
                if reset {
                    reader = Reader::default();
                }
                let start = Instant::now();
                assert_eq!(read(&mut reader, black_box(frame)), expected);
                samples.push(start.elapsed().as_nanos());
            }
            samples.sort_unstable();
            println!(
                "{name} n=100 ns p50={} p95={} max={}",
                samples[49], samples[94], samples[99]
            );
        }
    }

    #[test]
    fn real_hud_and_negative_pages() {
        let mut r = Reader::default();
        for file in [
            "realms/realm-season-map.png",
            "realms/network-dialog.png",
            "realms/barbarian-flare-1.png",
        ] {
            assert_eq!(read(&mut r, &image(file)), Vote::NoIcon, "{file}");
        }
        for file in ["realms/realm-season-hud.png", "class/eternal-tree-pan.png"] {
            let img = image(file);
            assert_eq!(read(&mut r, &img), Vote::Skill(Barbarian), "{file}");
            let started = Instant::now();
            for _ in 0..100 {
                assert_eq!(
                    read(&mut r, std::hint::black_box(&img)),
                    Vote::Skill(Barbarian)
                );
            }
            println!(
                "{file} same pixels: {:.2} us/read",
                started.elapsed().as_secs_f64() * 1e4
            );
        }
    }
}
