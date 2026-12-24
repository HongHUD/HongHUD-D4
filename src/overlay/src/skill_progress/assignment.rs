//! Centered skill assignment popup. A tooltip may cover the title but leave the left column
//! and the separate six-slot action bar exposed. Never read the skill grid
//! as bindings or treat an item-granted rank as a learned skill.
use super::{observe_bar, supported, Bar, Binding, RimFrame, ViewKind};
use crate::build_data::{BuildData, BuildVariant};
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
pub(crate) struct View(Bar);

impl View {
    pub(crate) fn summary(self, variant: &BuildVariant) -> Option<String> {
        self.0.summary(variant.skill_plan.as_deref()?)
    }

    // Numbers run from left to right, including the mouse bindings. Position
    // each correction above its actual icon, outside its art and key cap.
    pub(crate) fn marks(self, variant: &BuildVariant) -> impl Iterator<Item = (i32, usize)> + '_ {
        variant.skill_plan.iter().flat_map(move |plan| {
            plan.slots
                .iter()
                .enumerate()
                .filter_map(move |(i, target)| {
                    let Binding::Equipped(pos) = self.0.binding(target.as_ref()?.icon) else {
                        return None;
                    };
                    (pos != i + 1).then(|| ([1070, 1154, 1238, 1322, 1406, 1490][pos - 1], i + 1))
                })
        })
    }
}

#[derive(Default)]
pub(crate) struct Reader {
    pixels: Vec<u8>,
    bar: Bar,
    class: String,
}

impl Reader {
    // A verified weapon card owns this frame even when the selected variant
    // has no weapon goal. Do not reuse an earlier bar reading underneath it.
    pub(crate) fn views(
        &mut self,
        f: &Frame<'_>,
        build: &BuildData,
        index: usize,
        class: Option<&str>,
    ) -> (Option<View>, Option<crate::arsenal::View>) {
        let bar = build
            .variants
            .get(index)
            .and_then(|v| self.read(f, v, class));
        if bar.is_some() && !crate::arsenal::page(f) {
            (bar, None)
        } else {
            (None, crate::arsenal::read(f, build, index, class))
        }
    }

    pub(crate) fn read(
        &mut self,
        f: &Frame<'_>,
        variant: &BuildVariant,
        class: Option<&str>,
    ) -> Option<View> {
        let plan = variant.skill_plan.as_deref()?;
        if class != Some(plan.class.as_str()) || !available(variant) || !page(f) {
            return None;
        }
        // Includes every icon_at sample, with room for all nine offsets.
        // Reuse observations only on byte-for-byte identity, never the plan.
        if (f.width, f.height) != (2560, 1440) {
            let bar = observe_bar(
                &RimFrame {
                    pixels: f.pixels,
                    width: f.width,
                    height: f.height,
                },
                &plan.class,
                ViewKind::Panel,
                None,
            );
            return bar.summary(plan).is_some().then_some(View(bar));
        }
        let rows = || {
            (1306..1376).map(|y| {
                let i = 4 * (y * f.width + 1034);
                &f.pixels[i..i + 492 * 4]
            })
        };
        if self.class != plan.class || !self.pixels.chunks_exact(492 * 4).eq(rows()) {
            self.class.clone_from(&plan.class);
            self.pixels.clear();
            self.pixels.reserve(70 * 492 * 4);
            for row in rows() {
                self.pixels.extend_from_slice(row);
            }
            self.bar = observe_bar(
                &RimFrame {
                    pixels: f.pixels,
                    width: f.width,
                    height: f.height,
                },
                &plan.class,
                ViewKind::Panel,
                None,
            );
        }
        plan.slots
            .iter()
            .flatten()
            .any(|goal| {
                supported(&plan.class, goal.icon) && self.bar.binding(goal.icon) != Binding::Unknown
            })
            .then_some(View(self.bar))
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
        let marks = |bar| View(Bar(bar)).marks(&variant).collect::<Vec<_>>();
        assert_eq!(
            marks([Some(9), None, None, None, Some(7), Some(5)]),
            [(1406, 1), (1070, 2)]
        );
        assert!(marks([Some(7), Some(9), None, None, None, None]).is_empty());
        assert!(marks([None, None, Some(7), None, Some(7), None]).is_empty());
    }
}
