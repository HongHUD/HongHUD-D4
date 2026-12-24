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
    surface: (usize, usize),
    pixels: Vec<u8>,
    owner: Option<(CharacterClass, u32)>,
    confidence: Option<f32>,
}

impl Slot {
    fn crisp_rails(frame: &RimFrame<'_>, x: f32, scale: f32) -> Option<()> {
        let center = x.round() as usize;
        let margin = (29. * scale).ceil().max(13.) as usize;
        if center < margin || center + margin >= frame.width {
            return None;
        }
        let green = |x: usize, y: usize| frame.pixels[4 * (y * frame.width + x) + 1];
        // The strokes are a pixel apart. Scaling and rounding the 1440p
        // positions misses them at 1600p.
        let (top, shadow, trough, end, gap) = match frame.height {
            1351 => (1210, 1216, 1291, 1295, 1296),
            1440 => (1290, 1295, 1377, 1380, 1382),
            1600 => (1434, 1439, 1531, 1534, 1535),
            h => {
                // Locate the alternating strokes near the scaled rail. Their
                // separation rounds independently of the icon center.
                let row = |inset: f32| h - (inset * scale).round() as usize;
                let top = row(120.);
                let trough = row(50.4);
                let columns = [center - 12, center, center + 12];
                let agrees = |y, z, delta| {
                    columns
                        .iter()
                        .filter(|&&sx| green(sx, y).saturating_sub(green(sx, z)) >= delta)
                        .count()
                        >= 2
                };
                let shadow = row(115.);
                let top = (top - 1..=top + 1).find(|&y| agrees(y, shadow, 24))?;
                let trough = (trough - 2..=trough + 2)
                    .find(|&y| agrees(y - 1, y, 18) && agrees(y + 1, y, 18))?;
                let end = (trough + 2..=trough + 4).find(|&y| agrees(y, y + 1, 18))?;
                (top, shadow, trough, end, end + 1)
            }
        };
        // Verify the top rail and the three alternating bottom strokes of
        // this particular key. A tooltip may hide all five other keys.
        if [center - 12, center, center + 12]
            .into_iter()
            .filter(|&sx| {
                let lower = green(sx, trough);
                // A skill with charges (e.g. Sigil of Subversion) replaces
                // the outer stroke with a red/empty meter. The inner edge
                // below it stays visible even when every charge is empty.
                let meter = frame.height == 1440
                    && green(sx, shadow) <= 8
                    && (40..=50).contains(&green(sx, 1297))
                    && green(sx, 1297).saturating_sub(green(sx, 1303)) >= 15;
                (green(sx, top).saturating_sub(green(sx, shadow)) >= 24 || meter)
                    && green(sx, trough - 1).saturating_sub(lower) >= 18
                    && green(sx, trough + 1).saturating_sub(lower) >= 18
                    && green(sx, end).saturating_sub(green(sx, gap)) >= 18
            })
            .count()
            < 2
        {
            return None;
        }
        Some(())
    }

    // At fractional UI scales the lower rail can land between two pixels.
    // Measure the band across the icon rather than the brightest column. A
    // softened rail never authorizes an isolated skill, even a perfect icon.
    fn soft_rails(frame: &RimFrame<'_>, x: f32, scale: f32) -> bool {
        let center = x.round() as usize;
        let cols: [usize; 7] = std::array::from_fn(|i| {
            (center as f32 + (i as f32 - 3.) * 5. * scale).round() as usize
        });
        let row = |y: usize| -> i32 {
            let base = 4 * y * frame.width;
            cols.iter()
                .map(|&u| i32::from(frame.pixels[base + 4 * u + 1]))
                .sum()
        };
        let at = |v: f32| (frame.height as f32 - v * scale).round() as usize;
        let (top, base) = (at(120.), at(50.4));
        let d = (2.5 * scale).round() as usize;
        let g = (1.5 * scale).round().max(1.) as usize;
        let peak = |a, b| (a..=b).map(row).max().unwrap();
        let low = |a, b| (a..=b).map(row).min().unwrap();
        if peak(top - 2, top + 2) - low(top + g, top + 2 * d + 1) < 7 * 14 {
            return false;
        }
        (base - 2..=base + 2).any(|y| {
            let level = row(y);
            let outer = peak(y + 1, y + d);
            peak(y - d - 1, y - 1) - level >= 7 * 8
                && outer - level >= 7 * 8
                && outer - low(y + d, y + d + g + 1) >= 7 * 8
        })
    }

    fn rails(frame: &RimFrame<'_>, x: f32, scale: f32) -> Option<bool> {
        let center = x.round() as usize;
        let margin = (29. * scale).ceil().max(13.) as usize;
        if center < margin || center + margin >= frame.width {
            return None;
        }
        let crisp = Self::crisp_rails(frame, x, scale).is_some();
        (crisp || Self::soft_rails(frame, x, scale)).then_some(crisp)
    }

    fn read(
        &mut self,
        frame: &RimFrame<'_>,
        x: f32,
        scale: f32,
    ) -> Option<(CharacterClass, u32, bool)> {
        let crisp = Self::rails(frame, x, scale)?;
        let center = x.round() as usize;
        // The cache covers all nine point offsets and the 3x3 area check.
        // The rails are checked again even when the icon itself is unchanged.
        let y = frame.height as f32 - 79.5 * scale;
        let cy = y.round() as usize;
        let radius = (28. * scale).ceil() as usize;
        let stride = radius * 2 * 4;
        let bytes = stride * radius * 2;
        let rows = || {
            (cy - radius..cy + radius).map(|row| {
                let start = 4 * (row * frame.width + center - radius);
                &frame.pixels[start..start + stride]
            })
        };
        let surface = (frame.width, frame.height);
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
#[derive(PartialEq, Eq)]
pub(crate) struct BarStamp([Option<(bool, [u8; 64])>; 6]);

impl BarStamp {
    pub(crate) fn changed(&self, old: &Self) -> bool {
        self.0.iter().zip(&old.0).any(|(a, b)| match (a, b) {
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

fn slot_x(center: f32, i: usize, scale: f32) -> f32 {
    center + (i as f32 - 2.5) * 67.35 * scale
}

#[derive(Default)]
pub(crate) struct Reader([Slot; 6]);

impl Reader {
    pub(crate) fn stamp(pixels: &[u8], width: usize, height: usize, left_bar: Option<u16>) -> BarStamp {
        if height < 540
            || width < height
            || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(pixels.len())
        {
            return BarStamp([None; 6]);
        }
        let frame = RimFrame {
            pixels,
            width,
            height,
        };
        let scale = height as f32 / 1152.;
        let center = super::bar_center(&frame,left_bar);
        let y = height as f32 - 79.5 * scale;
        BarStamp(std::array::from_fn(|slot| {
            let x = slot_x(center, slot, scale);
            let crisp = Slot::rails(&frame, x, scale)?;
            let offset = |i: usize| (i as f32 - 3.5) * (52. / 8.) * scale;
            let patch = std::array::from_fn(|i| {
                let u = (x + offset(i % 8)) as usize;
                let v = (y + offset(i / 8)) as usize;
                let p = &pixels[4 * (v * width + u)..];
                ((3 * p[2] as u16 + 6 * p[1] as u16 + p[0] as u16) / 10) as u8
            });
            Some((crisp, patch))
        }))
    }

    pub(crate) fn read(&mut self, pixels: &[u8], width: usize, height: usize) -> Vote {
        // The bar center is independent of the current guide and is shared
        // with skill assignment. Hidden bars provide no evidence.
        if height < 540
            || width < height
            || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(pixels.len())
        {
            return Vote::NoIcon;
        }
        let f = RimFrame {
            pixels,
            width,
            height,
        };
        let scale = height as f32 / 1152.;
        let center = super::bar_center(&f,None);
        let mut vote = Vote::NoIcon;
        let mut first = None;
        let mut sufficient = false;
        for (i, slot) in self.0.iter_mut().enumerate() {
            let x = slot_x(center, i, scale);
            if let Some((class, icon, crisp)) = slot.read(&f, x, scale) {
                if vote != Vote::NoIcon && vote != Vote::Skill(class) {
                    return Vote::Conflict;
                }
                sufficient |= crisp || *first.get_or_insert(icon) != icon;
                vote = Vote::Skill(class);
            }
        }
        if sufficient {
            vote
        } else {
            Vote::NoIcon
        }
    }
}

/// Only expose measured template correlations. Never convert a boolean rule
/// into a percentage. Recompute on the requested frame off the render thread.
pub(crate) fn scores(pixels: &[u8], width: usize, height: usize) -> [Option<f32>; 6] {
    let mut reader = Reader::default();
    reader.read(pixels, width, height);
    reader.0.map(|s| s.confidence)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_class::{ClassFrame, ClassTracker};
    use std::time::{Duration, Instant};
    use CharacterClass::*;

    fn image(name: &str) -> Vec<u8> {
        image_at(name, 1440)
    }
    fn image_at(name: &str, height: u32) -> Vec<u8> {
        let mut img = image::open(format!("../../test/fixtures/{name}"))
            .unwrap()
            .into_rgba8();
        assert_eq!(img.dimensions(), (2560, height));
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
    fn restored_bar_identifies_without_panel_or_globe() {
        let mut img = image::open("../../test/fixtures/class/restored-bar.png")
            .unwrap()
            .into_rgba8();
        for pixel in img.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let mut r = Reader::default();
        assert_eq!(r.read(img.as_raw(), 2542, 1333), Vote::Skill(Barbarian));
        for w in [1920, 3440] {
            let mut centered = image::RgbaImage::new(w, 1333);
            image::imageops::replace(&mut centered, &img, (w as i64 - 2542) / 2, 0);
            assert_eq!(
                r.read(centered.as_raw(), w as usize, 1333),
                Vote::Skill(Barbarian)
            );
        }
        let mut no_top = img.clone();
        no_top.as_mut()[..1201 * 2542 * 4].fill(0);
        assert_eq!(r.read(no_top.as_raw(), 2542, 1333), Vote::NoIcon);
        img.as_mut()[1274 * 2542 * 4..].fill(0);
        assert_eq!(r.read(img.as_raw(), 2542, 1333), Vote::NoIcon);
    }

    #[test]
    fn fractional_rails_need_different_skill_images_when_fine_strokes_merge() {
        let src =
            image::RgbaImage::from_raw(2560, 1440, image("class/eternal-tree-start.png")).unwrap();
        let bar = image::imageops::crop_imm(&src, 960, 1248, 640, 192);
        let mut r = Reader::default();
        for (w, h) in [
            (1280, 720),
            (1600, 900),
            (1920, 1080),
            (2560, 1080),
            (2048, 1152),
            (3440, 1440),
            (3840, 2160),
        ] {
            let mut img = image::RgbaImage::new(w, h);
            let panel = image::imageops::resize(
                &*bar,
                640 * h / 1440,
                192 * h / 1440,
                image::imageops::FilterType::Triangle,
            );
            image::imageops::replace(
                &mut img,
                &panel,
                ((w - panel.width()) / 2) as i64,
                (h - panel.height()) as i64,
            );
            let vote =
                |r: &mut Reader, im: &image::RgbaImage| r.read(im.as_raw(), w as usize, h as usize);
            assert_eq!(vote(&mut r, &img), Vote::Skill(Barbarian), "{w}x{h}");
            if w == 1920 {
                let mut isolated = image::RgbaImage::new(w, h);
                let one = image::imageops::crop_imm(&img, 774, 959, 56, 87);
                image::imageops::replace(&mut isolated, &*one, 774, 959);
                assert_eq!(vote(&mut r, &isolated), Vote::NoIcon);
                image::imageops::replace(&mut isolated, &*one, 837, 959);
                assert_eq!(vote(&mut r, &isolated), Vote::NoIcon);
            }
            let bottom = ((h - h * 52 / 1152) * w * 4) as usize;
            img.as_mut()[bottom..].fill(0);
            assert_eq!(vote(&mut r, &img), Vote::NoIcon, "no lower rail {w}x{h}");
        }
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

    #[test]
    fn real_1600p_bar_rejects_covered_slots_and_survives_resize() {
        let mut reader = Reader::default();
        let helm = image_at("25cq-helm.png", 1600);
        let pants = image_at("25cq-pants.png", 1600);
        let other = image("class/eternal-assign.png");
        for src in [&helm, &pants] {
            assert_eq!(reader.read(src, 2560, 1600), Vote::Skill(Sorcerer));
            assert_eq!(read(&mut reader, &other), Vote::Skill(Barbarian));
            assert_eq!(reader.read(src, 2560, 1600), Vote::Skill(Sorcerer));
        }
        // The long pants tooltip covers the right half of the bar.
        // The third icon (Power 146743) remains visible in both captures.
        let mut dst = vec![0; helm.len()];
        for (src, accepted) in [
            (&helm, [true, true, true, true, true, false]),
            (&pants, [true, true, true, false, false, false]),
        ] {
            for (i, x) in [1046, 1140, 1233, 1327, 1420, 1514].into_iter().enumerate() {
                dst.fill(0);
                for y in 1430..1537 {
                    let a = (y * 2560 + x - 40) * 4;
                    dst[a..a + 80 * 4].copy_from_slice(&src[a..a + 80 * 4]);
                }
                let vote = if accepted[i] {
                    Vote::Skill(Sorcerer)
                } else {
                    Vote::NoIcon
                };
                assert_eq!(reader.read(&dst, 2560, 1600), vote, "key {i}");
                let f = ClassFrame::new(&dst, 2560, 1600).unwrap();
                let mut tracker = ClassTracker::default();
                let now = Instant::now();
                tracker.update(f, now, false);
                assert_eq!(tracker.confirmed(), None);
                tracker.update(f, now + Duration::from_millis(110), false);
                assert_eq!(tracker.confirmed(), accepted[i].then_some(Sorcerer));
                dst[1530 * 2560 * 4..].fill(0);
                assert_eq!(reader.read(&dst, 2560, 1600), Vote::NoIcon);
            }
        }
        assert_eq!(
            reader.read(&helm[..helm.len() - 1], 2560, 1600),
            Vote::NoIcon
        );
        assert_eq!(reader.read(&helm, 2560, 1440), Vote::NoIcon);
    }

    #[test]
    fn warlock_includes_summon_art_without_the_globe() {
        let mut reader = Reader::default();
        let now = Instant::now();
        for file in [
            "class/eternal-warlock-hud.png",
            "class/eternal-warlock-tree.png",
        ] {
            let img = image(file);
            assert_eq!(read(&mut reader, &img), Vote::Skill(Warlock));
            assert_eq!(reader.0[1].owner, Some((Warlock, 2395451)));
            for i in 0..6 {
                let one = isolate(&img, i);
                assert_eq!(read(&mut reader, &one), Vote::Skill(Warlock), "{file} {i}");
                let mut hidden = one;
                hidden[..1304 * 2560 * 4].fill(0);
                assert_eq!(read(&mut reader, &hidden), Vote::NoIcon);
            }
        }
        // A complete tooltip rim obscures the icon. Recheck the same cache
        // after the highlight leaves, then require two independent readings.
        let original = image("class/eternal-warlock-tree.png");
        let one = isolate(&original, 5);
        let hidden = isolate(&image("class/warlock-sixth.png"), 5);
        assert_eq!(read(&mut reader, &one), Vote::Skill(Warlock));
        assert_eq!(read(&mut reader, &hidden), Vote::NoIcon);
        assert_eq!(read(&mut reader, &one), Vote::Skill(Warlock));
        let frame = ClassFrame::new(&one, 2560, 1440).unwrap();
        let mut single = ClassTracker::default();
        for ms in [0, 50, 110] {
            single.update(frame, now + Duration::from_millis(ms), false);
            assert_eq!(single.confirmed(), (ms >= 100).then_some(Warlock));
        }
        // The wrong build, a prior character and its cached skills cannot
        // override the current bar.
        let mut tracker = ClassTracker::default();
        for (file, class) in [
            ("class/eternal-tree-pan.png", Barbarian),
            ("class/eternal-warlock-tree.png", Warlock),
        ] {
            let img = image(file);
            let f = ClassFrame::new(&img, 2560, 1440).unwrap();
            tracker.update(f, now, false);
            assert_eq!(tracker.confirmed(), None);
            tracker.update(f, now + Duration::from_millis(110), false);
            assert_eq!(tracker.confirmed(), Some(class));
            tracker.update(f, now + Duration::from_millis(120), true);
            assert_eq!(tracker.confirmed(), None);
        }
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
    #[ignore = "requires D3D11 hardware"]
    fn gpu_all_icons_and_conflict() {
        let db = catalog();
        let mut gpu = crate::capture::gpu_reader();
        let original = image("class/seasonal-assign.png");
        let mut dst = isolate(&original, 0);
        for t in &db.items {
            paint(&mut dst, 0, t, t);
            assert_eq!(
                gpu(&dst, (2560, 1440)).vote,
                Vote::Skill(db.owners[&t.icon].0),
                "icon {}",
                t.icon
            );
        }
        let foreign = db
            .items
            .iter()
            .find(|t| db.owners[&t.icon].0 == Sorcerer)
            .unwrap();
        let mut mixed = original.clone();
        paint(&mut mixed, 0, foreign, foreign);
        assert_eq!(gpu(&mixed, (2560, 1440)).vote, Vote::Conflict);
        assert_eq!(gpu(&original, (2560, 1440)).vote, Vote::Skill(Barbarian));
    }

    #[test]
    fn every_template_has_one_owner_and_conflicting_slots_do_not_vote() {
        let db = catalog();
        assert_eq!(db.items.len(), 351);
        let original = image("class/seasonal-assign.png");
        let mut dst = isolate(&original, 0);
        let mut reader = Reader::default();
        let mut stamps = Vec::new();
        for t in &db.items {
            paint(&mut dst, 0, t, t);
            assert_eq!(
                read(&mut reader, &dst),
                Vote::Skill(db.owners[&t.icon].0),
                "icon {}",
                t.icon
            );
            stamps.push((db.owners[&t.icon].0, Reader::stamp(&dst, 2560, 1440,None)));
        }
        // A single visible slot may be the only sign that selection was missed.
        let mut pairs = 0;
        for (i, (owner, stamp)) in stamps.iter().enumerate() {
            for (other, next) in &stamps[..i] {
                if owner != other {
                    assert!(stamp.changed(next), "{owner:?} -> {other:?}");
                    pairs += 1;
                }
            }
        }
        assert_eq!(pairs, 53_651);
        let group = |hero| {
            db.items
                .iter()
                .filter(move |t| db.owners[&t.icon].0 == hero)
        };
        let foreign = group(Sorcerer).next().unwrap();
        let mut mixed = original.clone();
        paint(&mut mixed, 0, foreign, foreign);
        assert_eq!(read(&mut reader, &mixed), Vote::Conflict);
        assert_eq!(read(&mut reader, &original), Vote::Skill(Barbarian));

        let (mut best, mut pair) = (0., None);
        for (i, a) in db.items.iter().enumerate() {
            for b in &db.items[..i] {
                if db.owners[&a.icon].0 == db.owners[&b.icon].0 {
                    continue;
                }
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
        let sixth = isolate(&image("class/eternal-warlock-tree.png"), 5);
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
            ("one fine icon", &sixth, true, Vote::Skill(Warlock)),
            ("static fine icon", &sixth, false, Vote::Skill(Warlock)),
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
