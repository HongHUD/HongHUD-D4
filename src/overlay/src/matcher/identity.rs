//! Class proof for a cold start inside a skill tree. This reader has no
//! build, selected skill list or cached pose. A pair of different squares
//! needs consistent geometry. A solitary square needs its own upgrades.
use super::{AnchorHit, RectI, SkillSignature, SkillTreeMatcher, ViewKind, SKILL_ART_WIDTH};
use crate::{
    character_class::{CharacterClass, PanelMatch},
    paragon::Frame,
};
use std::{collections::HashMap, sync::LazyLock};

struct Art {
    owner: CharacterClass,
    position: (f32, f32),
    intensity: [u8; 256],
}

static SKILLS: LazyLock<Vec<Art>> = LazyLock::new(|| {
    let mut groups: HashMap<String, Vec<SkillSignature>> = serde_json::from_str(include_str!(
        "../../../../data/assets/skill_tree_anchors.json"
    ))
    .unwrap_or_default();
    let mut out = Vec::new();
    for owner in CharacterClass::ALL {
        let Some(rows) = groups.remove(owner.id()).filter(|r| !r.is_empty()) else {
            return Vec::new();
        };
        for skill in rows {
            let data = skill.pixels.as_bytes();
            if data.len() != 512 || !data.iter().all(u8::is_ascii_hexdigit) {
                return Vec::new();
            }
            let intensity = std::array::from_fn(|i| {
                u8::from_str_radix(&skill.pixels[2 * i..2 * i + 2], 16).unwrap()
            });
            out.push(Art {
                owner,
                position: (skill.x, skill.y),
                intensity,
            });
        }
    }
    out
});

pub(crate) fn tree_clip(frame: &Frame<'_>, view: ViewKind) -> Option<RectI> {
    match view {
        ViewKind::Fullscreen => Some(SkillTreeMatcher::fullscreen_clip_rect(
            frame.width,
            frame.height,
        )),
        ViewKind::Panel => Some(SkillTreeMatcher::panel_clip_rect(frame.width, frame.height)),
        ViewKind::None => None,
    }
}

#[derive(Clone, Copy)]
struct Rail {
    x: f32,
    y: f32,
    half: f32,
}

// Gather nearly continuous vertical edges in a single row-major pass. The
// multiple nested borders of an icon are useful even for dark unlearnt skills.
fn rails(f: &Frame<'_>, clip: RectI, cancelled: &impl Fn() -> bool) -> Option<Vec<Rail>> {
    let h = f.height as f32;
    let step = (h / 840.).round().max(1.) as usize;
    let gap = (h / 600.).round().max(2.) as usize;
    let lo = (h * 0.014).round().max(10.) as usize;
    let hi = (h * 0.129) as usize;
    let x0 = clip.x.max(0) as usize;
    let x1 = ((clip.x + clip.w) as usize)
        .min(f.width)
        .checked_sub(step)?;
    if x0 >= x1 {
        return None;
    }
    let bottom = ((clip.y + clip.h) as usize).min(f.height);
    let mut lanes = vec![(0usize, 0usize); x1 - x0];
    let mut found = Vec::new();
    for y in clip.y.max(0) as usize..bottom {
        if y % 32 == 0 && cancelled() {
            return None;
        }
        let row = &f.pixels[4 * (y * f.width + x0)..4 * (y * f.width + x1 + step)];
        for (i, (start, last)) in lanes.iter_mut().enumerate() {
            if row[4 * i + 1].abs_diff(row[4 * (i + step) + 1]) >= 14 {
                if *start == 0 {
                    *start = y;
                }
                *last = y;
            } else if *start != 0 && y - *last > gap {
                let length = *last + 1 - *start;
                if length >= lo && length < hi {
                    found.push(Rail {
                        x: (x0 + i) as f32 + step as f32 * 0.5,
                        y: *start as f32 + length as f32 * 0.5,
                        half: length as f32 * 0.5,
                    });
                    if found.len() > 16_384 {
                        return None;
                    }
                }
                *start = 0;
            }
        }
    }
    found.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y)));
    Some(found)
}

fn candidates(rails: &[Rail], height: usize, cancelled: &impl Fn() -> bool) -> Option<Vec<Rail>> {
    let mut boxes = Vec::new();
    for (i, left) in rails.iter().enumerate() {
        if i % 32 == 0 && cancelled() {
            return None;
        }
        let margin = 0.30 * left.half + 3.;
        let edge = left.x + 2. * left.half;
        let lo = (i + 1).max(rails.partition_point(|v| v.x < edge - margin));
        for right in &rails[lo..] {
            if right.x > edge + margin {
                break;
            }
            if (left.y - right.y).abs() > 0.135 * left.half + 2.
                || (left.half - right.half).abs() > 0.15 * left.half + 2.
            {
                continue;
            }
            if (right.x - left.x) < height as f32 * 0.014 {
                continue;
            }
            boxes.push(Rail {
                x: (left.x + right.x) * 0.5,
                y: (left.y + right.y) * 0.5,
                half: (right.x - left.x) * 0.5,
            });
            if boxes.len() > 16_384 {
                return None;
            }
        }
    }
    boxes.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    let mut groups: Vec<Vec<Rail>> = Vec::new();
    for (i, b) in boxes.into_iter().enumerate() {
        if i % 32 == 0 && cancelled() {
            return None;
        }
        if let Some(group) = groups
            .iter_mut()
            .rev()
            .take_while(|g| b.x - g[0].x < height as f32 * 0.024)
            .find(|g| (b.x - g[0].x).abs() + (b.y - g[0].y).abs() < 0.22 * b.half + 1.)
        {
            group.push(b);
        } else {
            groups.push(vec![b]);
        }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
    Some(
        groups
            .into_iter()
            .take(32)
            .take_while(|g| g.len() >= 2)
            .map(|mut g| {
                let mut median = |get: fn(&Rail) -> f32| {
                    g.sort_unstable_by(|a, b| get(a).total_cmp(&get(b)));
                    (get(&g[g.len() / 2]) + get(&g[(g.len() - 1) / 2])) * 0.5
                };
                Rail {
                    x: median(|r| r.x),
                    y: median(|r| r.y),
                    half: median(|r| r.half),
                }
            })
            .collect(),
    )
}

#[derive(Clone, Copy)]
struct SkillMatch<'a> {
    art: &'a Art,
    score: f32,
    scale: f32,
}

impl SkillMatch<'_> {
    // A clear winner at one size can conflict with a clear winner at another.
    // Never resolve two different skills by template size or traversal order.
    fn merge(self, other: Self) -> Result<Self, ()> {
        if self.art.owner != other.art.owner || self.art.position != other.art.position {
            return Err(());
        }
        Ok(if self.score >= other.score {
            self
        } else {
            other
        })
    }
}

fn read(
    f: &Frame<'_>,
    clip: RectI,
    drawer: Option<crate::skill_progress::drawer::Drawer>,
    square: Rail,
) -> Result<Option<(CharacterClass, AnchorHit)>, ()> {
    let (x, y) = (square.x, square.y);
    let mut best: Option<SkillMatch<'_>> = None;
    // Check the midpoints too. At intermediate zoom the art can fall
    // between neighboring sizes even when the outer rim is well localized.
    let sizes = [1.38, 1.53, 1.72, 1.89, 2.04];
    for ratio in sizes
        .into_iter()
        .chain(sizes.windows(2).map(|w| (w[0] + w[1]) * 0.5))
    {
        let side = square.half * ratio;
        if side < 12.
            || !SkillTreeMatcher::inside_skill_canvas(
                f.width,
                f.height,
                clip,
                drawer,
                x,
                y,
                side * 0.5 + 1.,
            )
        {
            continue;
        }
        let mut pixels = [0; 256];
        for (i, value) in pixels.iter_mut().enumerate() {
            let luma = |u: f32, v: f32| {
                let a = (x + ((i % 16) as f32 + u - 8.) * side / 16.) as usize;
                let b = (y + ((i / 16) as f32 + v - 8.) * side / 16.) as usize;
                let j = 4 * (b * f.width + a);
                77 * u32::from(f.pixels[j + 2])
                    + 150 * u32::from(f.pixels[j + 1])
                    + 29 * u32::from(f.pixels[j])
            };
            *value = ((luma(0.25, 0.25) + luma(0.75, 0.25) + luma(0.25, 0.75) + luma(0.75, 0.75))
                / 1024) as u8;
        }
        let mut next = 0f32;
        let mut first = None;
        let mut score = 0f32;
        for a in SKILLS.iter() {
            let Some(c) = crate::ui_layout::correlation(&pixels, &a.intensity) else {
                continue;
            };
            if c > score {
                next = score;
                score = c;
                first = Some(a);
            } else {
                next = next.max(c);
            }
        }
        if score > 0.80 && score - next >= 0.09 {
            let found = SkillMatch {
                art: first.ok_or(())?,
                score,
                scale: side / SKILL_ART_WIDTH,
            };
            best = Some(match best {
                Some(old) => old.merge(found)?,
                None => found,
            });
        }
    }
    Ok(best.map(|hit| {
        (
            hit.art.owner,
            AnchorHit {
                canvas: hit.art.position,
                screen: (x, y),
                scale: hit.scale,
                score: hit.score,
            },
        )
    }))
}

// At high zoom the other squares can be offscreen. Require the exact
// icon, its bezel, connectors and four tips from at least two arms.
fn verified_branch(
    f: &Frame<'_>,
    clip: RectI,
    owner: CharacterClass,
    hit: AnchorHit,
) -> Option<PanelMatch> {
    use super::{skill_arms, RimFrame, FINE_T};
    static LAYOUTS: LazyLock<HashMap<String, Vec<skill_arms::Layout>>> = LazyLock::new(|| {
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/skill_arms.json")))
            .unwrap_or_default()
    });
    let shape = LAYOUTS.get(owner.id()).and_then(|rows| {
        rows.iter().find(|s| {
            (s.center[0] - hit.canvas.0).abs() < 0.11 && (s.center[1] - hit.canvas.1).abs() < 0.11
        })
    })?;
    let art = SKILLS
        .iter()
        .find(|a| a.owner == owner && a.position == hit.canvas)?;
    let (fine, norm) =
        SkillTreeMatcher::skill_pixels::<FINE_T, { FINE_T * FINE_T }>(&art.intensity);
    let (score, x, y, w) = SkillTreeMatcher::refine_art(
        f.pixels,
        f.width,
        f.height,
        &fine,
        norm,
        hit.screen.0,
        hit.screen.1,
        hit.scale * SKILL_ART_WIDTH,
    );
    let scale = w / SKILL_ART_WIDTH;

    if score < 0.72
        || (scale / hit.scale - 1.).abs() > 0.15
        || !SkillTreeMatcher::has_skill_rim(f.pixels, f.width, f.height, x, y, scale)
    {
        return None;
    }
    let image = RimFrame {
        pixels: f.pixels,
        width: f.width,
        height: f.height,
    };
    let fitted = skill_arms::fit(&image, clip, (x, y), scale, &shape.arms)?;
    if (fitted / scale - 1.).abs() > 0.075 {
        return None;
    }
    // A solitary square loses its proof if the branches disappear while the
    // worker is running, even when the square itself has not moved.
    let tips = shape.arms.iter().flatten().filter_map(|tip| {
        let u = x + tip.to[0] * fitted;
        let v = y + tip.to[1] * fitted;
        (u > clip.x as f32
            && u < (clip.x + clip.w) as f32
            && v > clip.y as f32
            && v < (clip.y + clip.h) as f32)
            .then_some(((u, v), 36. * fitted))
    });
    Some(PanelMatch::branch(owner, f, ((x, y), w), tips))
}

pub(crate) fn identify_class(
    f: &Frame<'_>,
    view: ViewKind,
    cancelled: impl Fn() -> bool,
) -> Option<PanelMatch> {
    if cancelled() || !crate::ui_layout::valid(f) {
        return None;
    }
    let clip = tree_clip(f, view)?;
    let drawer = crate::skill_progress::drawer::bounds(
        &crate::icon_rim::RimFrame {
            pixels: f.pixels,
            width: f.width,
            height: f.height,
        },
        view,
    );
    let lines = rails(f, clip, &cancelled)?;
    let mut hits: Vec<AnchorHit> = Vec::new();
    let mut owner = None;

    for candidate in candidates(&lines, f.height, &cancelled)? {
        if cancelled() {
            return None;
        }
        // An ambiguous square vetoes a proof from the rest of this canvas.
        let Some((hero, hit)) = read(f, clip, drawer, candidate).ok()? else {
            continue;
        };
        if owner.is_some_and(|old| old != hero) {
            return None;
        }

        owner = Some(hero);
        hits.push(hit);
    }
    let hero = owner?;
    if cancelled() {
        return None;
    }
    // At intermediate zoom levels the discrete art sizes can miss the peak
    // correlation. Keep the per-icon winner and separation requirements. If
    // neither is a strong anchor, independently require both square rims at
    // the common scale inferred from their native layout, not the art sizes.
    let mut pair = false;
    'pairs: for (index, &hit) in hits.iter().enumerate() {
        for &other in &hits[..index] {
            if cancelled() {
                return None;
            }
            if hit.canvas == other.canvas {
                continue;
            }
            let Some(pose) = other.pair(hit) else {
                continue;
            };
            if other.score.max(hit.score) >= 0.86
                || [hit, other].iter().all(|anchor| {
                    SkillTreeMatcher::has_skill_rim(
                        f.pixels,
                        f.width,
                        f.height,
                        anchor.screen.0,
                        anchor.screen.1,
                        pose.scale,
                    )
                })
            {
                pair = true;
                break 'pairs;
            }
        }
    }
    if pair {
        Some(PanelMatch::pair(
            hero,
            f,
            hits.iter()
                .map(|hit| (hit.screen, hit.scale * SKILL_ART_WIDTH)),
        ))
    } else if hits.len() == 1 && hits[0].score >= 0.90 {
        verified_branch(f, clip, hero, hits[0])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicting_skill_scales_have_no_unique_anchor() {
        // Check the decision on native skill identities, without constructing
        // an image or feeding simulated observations into the class tracker.
        for owner in CharacterClass::ALL {
            let mut skills = SKILLS.iter().filter(|a| a.owner == owner);
            let base = SkillMatch {
                art: skills.next().unwrap(),
                score: 1.,
                scale: 1.,
            };
            let alternative = SkillMatch {
                score: 0.9,
                scale: 1.1,
                ..base
            };
            assert_eq!(base.merge(alternative).unwrap().scale, base.scale);
            assert_eq!(alternative.merge(base).unwrap().scale, base.scale);
            for art in [
                skills.next().unwrap(),
                SKILLS.iter().find(|a| a.owner != owner).unwrap(),
            ] {
                let other = SkillMatch { art, ..alternative };
                assert!(base.merge(other).is_err());
                assert!(other.merge(base).is_err());
            }
        }
    }

    fn identify(img: &image::RgbaImage, view: ViewKind) -> Option<CharacterClass> {
        identify_class(
            &Frame {
                pixels: img.as_raw(),
                width: img.width() as usize,
                height: img.height() as usize,
            },
            view,
            || false,
        )
        .map(|result| result.hero)
    }

    fn square(img: &mut image::RgbaImage, art: &Art, (cx, cy): (i32, i32)) {
        for y in -34i32..34 {
            for x in -34i32..34 {
                let edge = x.max(-1 - x).max(y.max(-1 - y));
                let c = match edge {
                    0..=23 => art.intensity[((y + 24) / 3 * 16 + (x + 24) / 3) as usize],
                    29 | 31 | 33 => 170,
                    _ => 28,
                };
                img.put_pixel(
                    (cx + x) as u32,
                    (cy + y) as u32,
                    image::Rgba([c, c, c, 255]),
                );
            }
        }
    }

    #[test]
    fn all_classes_require_a_consistent_pair_of_different_skills() {
        let mut image = image::RgbaImage::new(1920, 1080);
        assert_eq!(SKILLS.len(), 194);
        for hero in CharacterClass::ALL {
            let skills = SKILLS
                .iter()
                .filter(|a| a.owner == hero)
                .collect::<Vec<_>>();
            let (a, b) = skills
                .iter()
                .enumerate()
                .find_map(|(i, a)| {
                    skills[i + 1..]
                        .iter()
                        .find(|b| {
                            let dx = (b.position.0 - a.position.0).abs();
                            let dy = (b.position.1 - a.position.1).abs();
                            dx.hypot(dy) > 115. && dy < 275. && dx < 340.
                        })
                        .map(|b| (*a, *b))
                })
                .unwrap();
            let center = (868, 470);
            let next = (
                868 + ((b.position.0 - a.position.0) * 0.96).round() as i32,
                470 + ((b.position.1 - a.position.1) * 0.96).round() as i32,
            );
            image.fill(24);
            square(&mut image, a, center);
            square(&mut image, b, next);
            assert_eq!(
                identify(&image, ViewKind::Fullscreen),
                Some(hero),
                "{hero:?}"
            );
            if hero == CharacterClass::Barbarian {
                image.fill(24);
                square(&mut image, a, center);
                assert_eq!(identify(&image, ViewKind::Fullscreen), None);
                square(&mut image, a, next);
                assert_eq!(identify(&image, ViewKind::Fullscreen), None);
                square(
                    &mut image,
                    SKILLS
                        .iter()
                        .find(|s| s.owner == CharacterClass::Warlock)
                        .unwrap(),
                    next,
                );
                assert_eq!(identify(&image, ViewKind::Fullscreen), None);
                image.fill(24);
                square(&mut image, a, center);
                square(&mut image, b, (next.0 + 85, next.1 + 139));
                assert_eq!(identify(&image, ViewKind::Fullscreen), None);
            }
        }
    }

    #[test]
    fn existing_skill_crops_prove_the_character_without_guide_or_action_bar() {
        for (suffix, left, view) in [
            ("full", 1600, ViewKind::Fullscreen),
            ("panel", 1640, ViewKind::Panel),
            ("single", 1640, ViewKind::Panel),
        ] {
            let mut crop = image::open(format!("../../test/fixtures/skill-pair-{suffix}.webp"))
                .unwrap()
                .to_rgba8();
            for p in crop.pixels_mut() {
                p.0.swap(0, 2);
            }
            let mut img = image::RgbaImage::new(2560, 1440);
            image::imageops::replace(&mut img, &crop, left, 0);
            fn make_frame(pixels: &[u8]) -> Frame<'_> {
                Frame {
                    pixels,
                    width: 2560,
                    height: 1440,
                }
            }
            let proof = identify_class(&make_frame(img.as_raw()), view, || false).unwrap();
            assert_eq!(proof.hero, CharacterClass::Barbarian, "{suffix}");
            assert!(proof.still_visible(&make_frame(img.as_raw())));
            // Leave the complete square intact and cover the upgrade arms.
            for row in img.as_mut().chunks_exact_mut(2560 * 4) {
                row[..2300 * 4].fill(0);
            }
            assert_eq!(identify(&img, view), None, "obscured {suffix}");
            assert!(
                !proof.still_visible(&make_frame(img.as_raw())),
                "obscured {suffix}"
            );
        }
    }
}
