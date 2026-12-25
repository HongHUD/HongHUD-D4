//! Identify a character from the actual action bar, independently of the
//! selected build. This does not establish the contents of the other slots.
use super::{visit_icons, RimFrame, Template, ICON_SCORE};
use crate::character_class::CharacterClass;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Vote {
    NoIcon,
    Skill(CharacterClass),
    Conflict,
}

impl Vote {
    // Weak borders require two different powers. Alternative art of the same
    // power cannot qualify. An opposing profession always takes precedence.
    pub(crate) fn resolve(slots: impl IntoIterator<Item = (CharacterClass, u32, bool)>) -> Self {
        let mut first = None;
        let mut supported = false;
        for (class, power, crisp) in slots {
            let (previous, id) = *first.get_or_insert((class, power));
            if previous != class {
                return Self::Conflict;
            }
            supported |= crisp || id != power;
        }
        match first {
            Some((class, _)) if supported => Self::Skill(class),
            _ => Self::NoIcon,
        }
    }
}

struct Catalog {
    items: Vec<Template>,
    // Frame IDs distinguish artwork. Power IDs prevent duplicate votes from
    // different artwork for the same action on a softened bar.
    owners: HashMap<u32, (CharacterClass, u32)>,
}

fn catalog() -> &'static Catalog {
    static CACHE: OnceLock<Catalog> = OnceLock::new();
    CACHE.get_or_init(|| {
        let bytes = include_bytes!("../../../../data/scene-skills.bin");
        const ROW: usize = 12 + 8 + 256;
        assert_eq!(bytes.len() % ROW, 0);
        let mut items = Vec::new();
        let mut owners = HashMap::new();
        for row in bytes.chunks_exact(ROW) {
            let id = std::str::from_utf8(&row[..12])
                .unwrap()
                .trim_end_matches('\0');
            let class = CharacterClass::ALL
                .into_iter()
                .find(|c| c.id() == id)
                .unwrap();
            let power = u32::from_le_bytes(row[12..16].try_into().unwrap());
            let icon = u32::from_le_bytes(row[16..20].try_into().unwrap());
            assert!(owners.insert(icon, (class, power)).is_none());
            let mut pixels: [f32; 256] = std::array::from_fn(|i| row[20 + i] as f32);
            let mean = pixels.iter().sum::<f32>() / 256.;
            let norm = pixels
                .iter()
                .map(|v| (v - mean).powi(2))
                .sum::<f32>()
                .sqrt();
            assert!(norm > 0.);
            for v in &mut pixels {
                *v = (*v - mean) / norm;
            }
            items.push(Template { icon, pixels });
        }
        Catalog { items, owners }
    })
}

pub(crate) fn gpu_icons() -> Vec<u32> {
    let c = catalog();
    let mut data = Vec::new();
    for item in &c.items {
        let (class, power) = c.owners[&item.icon];
        data.extend([class as u32, power]);
        data.extend(item.pixels.map(f32::to_bits));
    }
    data
}

impl Catalog {
    fn identify(
        &self,
        frame: &RimFrame<'_>,
        x: f32,
        y: f32,
        size: f32,
    ) -> Option<(CharacterClass, u32, f32)> {
        let mut best = 0.;
        let mut other = 0.;
        let mut winner = None;
        // Compare competing professions, not alternate renders of the same skill.
        for area in [true, false] {
            let record = |t: &Template, score: f32| {
                if score <= other {
                    return;
                }
                let owner = self.owners[&t.icon];
                let different = winner.is_some_and(|(hero, _)| hero != owner.0);
                if score > best {
                    if different {
                        other = best;
                    }
                    best = score;
                    winner = Some(owner);
                } else if different {
                    other = score;
                }
            };
            if area {
                visit_icons::<true>(frame, &self.items, x, y, size, record);
                // A clear area match avoids nine shifted point comparisons.
                if best >= 0.85 && best - other >= 0.16 {
                    break;
                }
            } else {
                visit_icons::<false>(frame, &self.items, x, y, size, record);
            }
        }
        winner
            .filter(|_| best >= ICON_SCORE && best - other >= 0.10)
            .map(|(hero, power)| (hero, power, best))
    }
}

#[derive(Default)]
struct Slot {
    surface: (usize, usize, i32, i32),
    pixels: Vec<u8>,
    owner: Option<(CharacterClass, u32)>,
    confidence: Option<f32>,
}

impl Slot {
    fn read(
        &mut self,
        frame: &RimFrame<'_>,
        pose: crate::capture::BarPose,
        slot: usize,
        scale: f32,
    ) -> Option<(CharacterClass, u32, bool)> {
        if pose.rails[slot] == 0 {
            return None;
        }
        let crisp = pose.rails[slot] == 2;
        let (x, y) = pose.slot(slot);
        let center = x.round() as usize;
        // A moving anchor invalidates the sampling phase even if the
        // previous icon's cache happens to have the same dimensions.
        let cy = y.round() as usize;
        let radius = (28. * scale).ceil() as usize;
        if radius == 0
            || center < radius
            || cy < radius
            || center + radius > frame.width
            || cy + radius > frame.height
        {
            return None;
        }
        let stride = radius * 2 * 4;
        let bytes = stride * radius * 2;
        let rows = || {
            (cy - radius..cy + radius).map(|row| {
                let start = 4 * (row * frame.width + center - radius);
                &frame.pixels[start..start + stride]
            })
        };
        let surface = (frame.width, frame.height, pose.x, pose.y);
        if self.surface != surface
            || self.pixels.len() != bytes
            || !self.pixels.chunks_exact(stride).eq(rows())
        {
            self.surface = surface;
            let hit = catalog().identify(frame, x, y, 52. * scale);
            self.confidence = hit.map(|(_, _, score)| score);
            self.owner = hit.map(|(hero, power, _)| (hero, power));
            self.pixels.clear();
            self.pixels.reserve(bytes);
            for row in rows() {
                self.pixels.extend_from_slice(row);
            }
        }
        self.owner.map(|(class, icon)| (class, icon, crisp))
    }
}

/// Sparse samples only decide whether to wake the matcher. They never vote for a class.
#[derive(PartialEq, Eq, Default)]
pub(crate) struct BarStamp(
    [Option<(bool, [u8; 64])>; 6],
    Option<([usize; 2], i32, i32, [u8; 6])>,
);

impl BarStamp {
    pub(crate) fn changed(&self, old: &Self) -> bool {
        self.1 != old.1
            || self.0.iter().zip(&old.0).any(|(a, b)| match (a, b) {
                (Some((sharp, next)), Some((was_sharp, before))) => {
                    // Global dimming of the same art need not wake all templates.
                    // A persistent difference still gets the delayed full check.
                    sharp != was_sharp
                        || (next
                            .iter()
                            .zip(before)
                            .filter(|(x, y)| x.abs_diff(**y) > 12)
                            .nth(2)
                            .is_some()
                            && !crate::ui_layout::correlation(next, before)
                                .is_some_and(|score| score >= 0.995))
                }
                _ => a.is_some() != b.is_some(),
            })
    }
}

#[derive(Default)]
pub(crate) struct Reader([Slot; 6]);

impl Reader {
    pub(crate) fn stamp(
        pixels: &[u8],
        width: usize,
        height: usize,
        bar_pose: Option<crate::capture::BarPose>,
    ) -> BarStamp {
        if height < 540
            || width < height
            || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(pixels.len())
        {
            return BarStamp::default();
        }
        let Some(pose) = bar_pose.filter(|p| p.client == [width, height]) else {
            return BarStamp::default();
        };
        let scale = height as f32 / 1152.;
        BarStamp(
            std::array::from_fn(|slot| {
                if pose.rails[slot] == 0 {
                    return None;
                }
                let (x, y) = pose.slot(slot);
                let margin = 26. * scale;
                if x < margin
                    || y < margin
                    || x + margin > width as f32
                    || y + margin > height as f32
                {
                    return None;
                }
                let crisp = pose.rails[slot] == 2;
                let offset = |i: usize| (i as f32 - 3.5) * (52. / 8.) * scale;
                let patch = std::array::from_fn(|i| {
                    let u = (x + offset(i % 8)) as usize;
                    let v = (y + offset(i / 8)) as usize;
                    let p = &pixels[4 * (v * width + u)..];
                    ((3 * p[2] as u16 + 6 * p[1] as u16 + p[0] as u16) / 10) as u8
                });
                Some((crisp, patch))
            }),
            Some(pose.sampling_key()),
        )
    }

    pub(crate) fn read(&mut self, pixels: &[u8], width: usize, height: usize) -> Vote {
        let Some(pose) = crate::capture::locate_bar(pixels, width, height) else {
            return Vote::NoIcon;
        };
        self.read_at(pixels, width, height, pose)
    }

    fn read_at(
        &mut self,
        pixels: &[u8],
        width: usize,
        height: usize,
        pose: crate::capture::BarPose,
    ) -> Vote {
        let f = RimFrame {
            pixels,
            width,
            height,
        };
        let scale = height as f32 / 1152.;
        Vote::resolve(
            self.0
                .iter_mut()
                .enumerate()
                .filter_map(|(i, slot)| slot.read(&f, pose, i, scale)),
        )
    }
}

/// Only expose measured template correlations. Never convert a boolean rule
/// into a percentage. Recompute on the requested frame off the render thread.
pub(crate) fn scores(
    pixels: &[u8],
    width: usize,
    height: usize,
    pose: Option<crate::capture::BarPose>,
) -> [Option<f32>; 6] {
    let mut reader = Reader::default();
    if let Some(pose) = pose.filter(|p| {
        p.client == [width, height]
            && width.checked_mul(height).and_then(|n| n.checked_mul(4)) == Some(pixels.len())
    }) {
        reader.read_at(pixels, width, height, pose);
    }
    reader.0.map(|s| s.confidence)
}

#[cfg(test)]
mod tests {
    use super::*;
    use CharacterClass::*;

    fn load(name: &str) -> (Vec<u8>, usize, usize) {
        let mut img = image::open(std::path::Path::new("../../test/fixtures").join(name))
            .unwrap()
            .into_rgba8();
        let (w, h) = img.dimensions();
        for p in img.pixels_mut() {
            p.0.swap(0, 2);
        }
        (img.into_raw(), w as _, h as _)
    }

    #[test]
    fn original_cards_exclude_hidden_slots_and_retain_the_visible_skill() {
        let mut reader = Reader::default();
        for (file, rails) in [
            ("25cq-helm.png", [2, 2, 2, 2, 2, 1]),
            ("25cq-pants.png", [2, 2, 2, 0, 0, 0]),
        ] {
            let (img, w, h) = load(file);
            assert_eq!((w, h), (2560, 1600));
            let bar = crate::capture::locate_bar(&img, w, h).unwrap();
            assert_eq!(bar.rails, rails);
            assert_eq!(bar.slot_bounds.map(|r| r.is_some()), rails.map(|r| r != 0));
            assert_eq!(reader.read(&img, w, h), Vote::Skill(Sorcerer));
            assert_eq!(reader.0[2].owner, Some((Sorcerer, 146743)));
            let values = scores(&img, w, h, Some(bar));
            for (i, r) in rails.into_iter().enumerate() {
                if r == 0 {
                    assert_eq!(values[i], None);
                }
            }
            // Reject mismatched buffer metadata before any access.
            assert_eq!(reader.read(&img[..img.len() - 1], w, h), Vote::NoIcon);
            assert_eq!(reader.read(&img, w, h - 1), Vote::NoIcon);
        }
    }

    #[test]
    fn real_inputs_at_different_client_sizes_never_reuse_a_stale_vote() {
        let mut r = Reader::default();
        for (file, expected) in [
            ("blacksmith-compare.jpg", Vote::Skill(Barbarian)),
            ("25cq-pants.png", Vote::Skill(Sorcerer)),
            ("paragon/root.jpg", Vote::NoIcon),
            ("controller-stash.jpg", Vote::Skill(Barbarian)),
            ("paragon/blood-rage.jpg", Vote::NoIcon),
            ("25cq-helm.png", Vote::Skill(Sorcerer)),
        ] {
            let (p, w, h) = load(file);
            assert_eq!(r.read(&p, w, h), expected, "{file}");
        }
    }

    #[test]
    fn all_native_icons_have_a_unique_owner_and_normalized_pixels() {
        let db = catalog();
        assert_eq!(db.items.len(), 351);
        assert_eq!(db.items.len(), db.owners.len());
        let gpu = gpu_icons();
        assert_eq!(gpu.len(), 258 * db.items.len());
        for (t, row) in db.items.iter().zip(gpu.chunks_exact(258)) {
            let (class, power) = db.owners[&t.icon];
            assert_eq!((class as u32, power), (row[0], row[1]));
            assert_eq!(row[2..], t.pixels.map(f32::to_bits));
            assert!(t.pixels.iter().sum::<f32>().abs() < 1e-4);
            assert!((t.pixels.iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 1e-4);
        }
        assert!(CharacterClass::ALL
            .iter()
            .all(|class| db.owners.values().any(|(hero, _)| hero == class)));
    }

    #[test]
    fn only_a_crisp_slot_or_distinct_powers_can_confirm_and_conflicts_win() {
        let db = catalog();
        for hero in CharacterClass::ALL {
            let mut powers = db
                .items
                .iter()
                .map(|t| db.owners[&t.icon])
                .filter_map(|(h, p)| (h == hero).then_some(p));
            let id = powers.next().unwrap();
            let other = powers.find(|&p| p != id).unwrap();
            let &(rival, power) = db.owners.values().find(|(h, _)| *h != hero).unwrap();
            let soft = (hero, id, false);
            let crisp = (hero, id, true);
            assert_eq!(Vote::resolve([]), Vote::NoIcon);
            assert_eq!(Vote::resolve([soft]), Vote::NoIcon);
            assert_eq!(Vote::resolve([soft, soft]), Vote::NoIcon);
            assert_eq!(
                Vote::resolve([soft, (hero, other, false)]),
                Vote::Skill(hero)
            );
            assert_eq!(Vote::resolve([crisp]), Vote::Skill(hero));
            assert_eq!(
                Vote::resolve([soft, crisp, (rival, power, false)]),
                Vote::Conflict
            );
        }
    }

    #[test]
    fn bar_stamp_ignores_diagnostic_changes_but_wakes_on_a_new_origin() {
        let (p, w, h) = load("25cq-helm.png");
        let pose = crate::capture::locate_bar(&p, w, h).unwrap();
        let stamp = Reader::stamp(&p, w, h, Some(pose));
        let mut key = pose;
        key.dividers = 0;
        key.slot_bounds = [None; 6];
        assert!(!stamp.changed(&Reader::stamp(&p, w, h, Some(key))));
        assert!(stamp.changed(&BarStamp::default()));
        let mut moved = stamp.1.unwrap();
        moved.1 += 1;
        assert!(stamp.changed(&BarStamp(stamp.0, Some(moved))));
    }
}
