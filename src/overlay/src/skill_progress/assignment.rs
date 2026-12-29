//! Centered skill assignment popup. A tooltip may cover the title but leave the left column
//! and the separate six-slot action bar exposed. Never read the skill grid
//! as bindings or treat an item-granted rank as a learned skill.
use super::{observe_bar, supported, Bar, Binding, RimFrame, ViewKind};
use crate::build_data::{BuildData, BuildVariant};
use crate::capture::BarPose;
use crate::matcher::RectI;
use crate::paragon::Frame;

pub(crate) fn page(f: &Frame<'_>) -> bool {
    if !crate::ui_layout::valid(f) {
        return false;
    }
    use crate::{scene_symbols::Symbol, ui_layout::Anchor};
    static CATEGORIES: std::sync::LazyLock<[Symbol; 3]> = std::sync::LazyLock::new(|| {
        [1777188871u32, 3047367406, 35213322]
            .map(|id| Symbol::filtered(&format!("scene-{id}"), 0.86, 33, 66).unwrap())
    });
    // All three independent category symbols must be visible together. A
    // lone skill icon or generic black diamond cannot open this page.
    [673., 769., 1153.]
        .into_iter()
        .zip(CATEGORIES.iter())
        .all(|(y, art)| art.score(f, Anchor::Center, 1064., y, 66.) >= 0.68)
}

pub(crate) fn available(variant: &BuildVariant) -> bool {
    variant.skill_plan.as_ref().is_some_and(|p| {
        super::templates(&p.class).is_some() && p.slots.iter().any(Option::is_some)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct View {
    bar: Bar,
    // A shifted frame must repaint the label even if its icon is unchanged.
    bounds: [Option<[i32; 4]>; 6],
}

// Left to right, including the two mouse bindings. Only uniquely observed
// icons can own a correction. Both slot numbers are one-based.
fn corrections(bar: Bar, variant: &BuildVariant) -> impl Iterator<Item = (usize, usize)> + '_ {
    variant.skill_plan.iter().flat_map(move |plan| {
        plan.slots.iter().enumerate().filter_map(move |(i, target)| {
            let Binding::Equipped(pos) = bar.binding(target.as_ref()?.icon) else {
                return None;
            };
            (pos != i + 1).then_some((pos, i + 1))
        })
    })
}

impl View {
    pub(crate) fn summary(self, variant: &BuildVariant) -> Option<String> {
        self.bar.summary(variant.skill_plan.as_deref()?)
    }

    pub(crate) fn marks(self, variant: &BuildVariant) -> impl Iterator<Item = (RectI, usize)> + '_ {
        corrections(self.bar, variant).filter_map(move |(pos, target)| {
            let [x, y, w, h] = self.bounds[pos - 1]?;
            Some((RectI { x, y, w, h }, target))
        })
    }
}

fn exclusive(
    focus: crate::arsenal::Focus,
    read_bar: impl FnOnce() -> Option<View>,
) -> (Option<View>, Option<crate::arsenal::View>) {
    match focus {
        crate::arsenal::Focus::Weapon(guide) => (None, guide),
        crate::arsenal::Focus::Skills => (read_bar(), None),
    }
}

#[derive(Default)]
pub(crate) struct Reader {
    pixels: Vec<u8>,
    bar: Bar,
    pose: Option<BarPose>,
    class: String,
}

impl Reader {
    pub(crate) fn views(
        &mut self,
        f: &Frame<'_>,
        build: &BuildData,
        index: usize,
        class: Option<&str>,
        pose: Option<BarPose>,
    ) -> (Option<View>, Option<crate::arsenal::View>) {
        let focus = crate::arsenal::focus(f, build, index, class);
        if matches!(focus, crate::arsenal::Focus::Weapon(_)) || pose.is_none() || class.is_none() {
            self.pose = None;
        }
        exclusive(focus, || self.read(f, build.variants.get(index)?, class, pose))
    }

    pub(crate) fn read(
        &mut self,
        f: &Frame<'_>,
        variant: &BuildVariant,
        class: Option<&str>,
        pose: Option<BarPose>,
    ) -> Option<View> {
        let plan = variant.skill_plan.as_deref()?;
        if class != Some(plan.class.as_str()) || !available(variant) || !page(f) {
            self.pose = None;
            return None;
        }
        let view = self.observe_slots(f, &plan.class, pose)?;
        plan.slots.iter().flatten()
            .any(|goal| supported(&plan.class, goal.icon) && view.bar.binding(goal.icon) != Binding::Unknown)
            .then_some(view)
    }

    fn observe_slots(
        &mut self,
        f: &Frame<'_>,
        class: &str,
        pose: Option<BarPose>,
    ) -> Option<View> {
        let pose = pose.filter(|p| p.client == [f.width, f.height] && crate::ui_layout::valid(f))?;
        // Cover all six 52-unit icon samples, their one-unit search shifts
        // and the one-pixel neighbourhood used for faint outlines.
        let radius = (27. * f.height as f32 / 1152.).ceil() as i32 + 1;
        let (first, y) = pose.slot(0);
        let left = (first.floor() as i32 - radius).max(0) as usize;
        let right = (pose.slot(5).0.ceil() as i32 + radius).min(f.width as i32);
        let top = (y.floor() as i32 - radius).max(0) as usize;
        let bottom = (y.ceil() as i32 + radius).min(f.height as i32);
        if right <= left as i32 || bottom <= top as i32 {
            return None;
        }
        let stride = (right as usize - left) * 4;
        let rows = || (top..bottom as usize).map(|y| {
            let start = (y * f.width + left) * 4;
            &f.pixels[start..start + stride]
        });
        // Cache only the observed icons. Always use the current guide and
        // measured slot bounds, including when the sample bytes match.
        if self.class != class
            || self.pose.map(BarPose::sampling_key) != Some(pose.sampling_key())
            || !self.pixels.chunks_exact(stride).eq(rows())
        {
            class.clone_into(&mut self.class);
            self.pose = Some(pose);
            self.pixels.clear();
            self.pixels.reserve((bottom as usize - top) * stride);
            for row in rows() {
                self.pixels.extend_from_slice(row);
            }
            self.bar = observe_bar(
                &RimFrame { pixels: f.pixels, width: f.width, height: f.height },
                class,
                ViewKind::Panel,
                Some(pose),
            );
        }
        let bounds = pose.slot_bounds;
        let bar = Bar(std::array::from_fn(|i| bounds[i].and(self.bar.0[i])));
        Some(View { bar, bounds })
    }

    // Actual slot observations are also useful on a verified sidebar frame.
    // The production page check still gates every guide mark and summary.
    #[cfg(test)]
    pub(crate) fn inspect(
        &mut self,
        f: &Frame<'_>,
        build: &BuildData,
        index: usize,
        class: Option<&str>,
        pose: Option<BarPose>,
    ) -> serde_json::Value {
        use serde_json::json;
        let variant = &build.variants[index];
        let detected = page(f) || crate::arsenal::page(f);
        let (assignment, weapon) = self.views(f, build, index, class, pose);
        assert!(detected || (assignment.is_none() && weapon.is_none()));
        let owner = class.filter(|&name| name == build.class_name);
        let raw = assignment.or_else(|| self.observe_slots(f, owner?, pose));
        let encode = |(r, target): (RectI, usize)| json!({"target":target, "bounds":[r.x,r.y,r.w,r.h]});
        // Expose the component calculation separately from the page-gated
        // publication. This is not an assertion that a popup was visible.
        let corrections = raw.into_iter().flat_map(|v| v.marks(variant)).map(encode).collect::<Vec<_>>();
        let bar = raw.map(|v| v.bar).unwrap_or_default();
        let bindings: [_; 6] = std::array::from_fn(|i| {
            let plan = variant.skill_plan.as_deref()?;
            let goal = plan.slots[i].as_ref()?;
            let state = if owner == Some(plan.class.as_str()) && supported(&plan.class, goal.icon) {
                bar.binding(goal.icon)
            } else {
                Binding::Unknown
            };
            let actual = if let Binding::Equipped(slot) = state { Some(slot) } else { None };
            Some(json!({"target":i + 1, "icon":goal.icon, "actual":actual, "absent":state == Binding::Absent}))
        });
        let marks = assignment.into_iter().flat_map(|v| v.marks(variant)).map(encode).collect::<Vec<_>>();
        json!({
            "page":detected, "icons":bar.0, "bindings":bindings, "marks":marks, "corrections":corrections,
            "summary":assignment.and_then(|v| v.summary(variant)),
            "arsenal":weapon.map(|v| json!({"x":v.x, "y":v.y, "matched":v.matched, "summary":v.summary})),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_data::{SkillGoal, SkillPlan};

    #[test]
    fn category_art_survives_resizing_but_not_a_covered_emblem() {
        use crate::ui_layout::{scaled_panel, Anchor};
        let mut im = image::open("../../test/fixtures/class/seasonal-assign.png")
            .unwrap()
            .into_rgba8();
        for p in im.pixels_mut() {
            p.0.swap(0, 2);
        }
        for (w, h) in [
            (1280, 720),
            (1600, 900),
            (1920, 1080),
            (2560, 1351),
            (3440, 1440),
            (3840, 2160),
        ] {
            let mut img = scaled_panel(&im, Anchor::Center, w, h);
            let visible = |im: &image::RgbaImage| {
                page(&Frame {
                    pixels: im.as_raw(),
                    width: w as usize,
                    height: h as usize,
                })
            };
            assert!(visible(&img), "{w}x{h}");
            let (x, y) = Anchor::Center.xy(w as i32, h as i32, 1064, 769);
            let radius = h as i32 / 40;
            for u in x - radius..x + radius {
                for v in y - radius..y + radius {
                    img.get_pixel_mut(u as u32, v as u32).0 = [0; 4];
                }
            }
            assert!(!visible(&img));
        }
    }

    #[test]
    fn badges_follow_actual_icons_and_never_invent_a_missing_slot() {
        let mut variant: BuildVariant =
            serde_json::from_str(r#"{"name":"test","totalPoints":0,"nodes":[]}"#).unwrap();
        assert!(!available(&variant));
        let target = |icon| {
            Some(SkillGoal {
                icon,
                name: String::new(),
            })
        };
        variant.skill_plan = Some(Box::new(SkillPlan {
            class: "Barbarian".into(),
            requested: 3,
            slots: [target(7), target(9), None, None, None, target(5)],
            rewards: Default::default(),
        }));
        let marks = |bar| corrections(Bar(bar), &variant).collect::<Vec<_>>();
        assert_eq!(
            marks([Some(9), None, None, None, Some(7), Some(5)]),
            [(5, 1), (1, 2)]
        );
        assert!(marks([Some(7), Some(9), None, None, None, None]).is_empty());
        assert!(marks([None, None, Some(7), None, Some(7), None]).is_empty());
    }

    #[test]
    fn weapon_card_owns_assignment_even_without_a_target() {
        let result = exclusive(crate::arsenal::Focus::Weapon(None), || {
            panic!("the card covers the assignment view")
        });
        assert_eq!(result, (None, None));
    }
}
