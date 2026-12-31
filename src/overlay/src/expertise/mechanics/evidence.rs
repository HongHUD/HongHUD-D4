//! Match the goal icon and the *independent* selected control in the class
//! sheet. Only the worker searches. The capture thread revokes an old result
//! when its sheet changes, even before a new candidate is available.
use super::{Goal, Plan};
use crate::{
    background::{Background, Ticket},
    character_class::CharacterClass,
    matcher::RectI,
    paragon::Frame,
    scene::{PanelInput, Scene},
    scene_symbols,
    ui_layout::{self, Anchor},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

// Logical half-size client sheet, right aligned like the other class panels.
const WIDTH: usize = 480;
const HEIGHT: usize = 720;
const ORIGIN: i32 = 1600;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Evidence {
    pub marks: [Option<Mark>; 5],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub rect: RectI,
    // The goal can be visible while the selector is hidden. False requires
    // positive evidence of a different choice, not just a missing texture.
    pub selected: Option<bool>,
    pub confidence: u8,
}
impl Mark {
    pub fn matched(self) -> bool {
        self.selected == Some(true)
    }
}
impl Evidence {
    pub fn matches(&self) -> u8 {
        self.marks.iter().enumerate().fold(0, |bits, (i, m)| {
            bits | (u8::from(m.is_some_and(Mark::matched)) << i)
        })
    }
}

#[derive(Clone, Copy)]
struct Hit {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    score: f32,
}
impl Hit {
    fn mark(self, selected: Option<bool>) -> Mark {
        Mark {
            rect: RectI {
                x: ORIGIN + self.x * 2 - self.w,
                y: self.y * 2 - self.h,
                w: self.w * 2,
                h: self.h * 2,
            },
            selected,
            confidence: (self.score * 100.).round().clamp(0., 100.) as u8,
        }
    }
    fn near(self, x: i32, y: i32) -> bool {
        (self.x - x).abs().max((self.y - y).abs()) < self.w.min(self.h) / 2
    }
}

struct Sheet {
    rgb: Vec<[u8; 3]>,
}
impl Sheet {
    fn new(f: &Frame<'_>, anchor: Anchor) -> Self {
        let mut rgb = Vec::with_capacity(WIDTH * HEIGHT);
        let left = if matches!(anchor, Anchor::Center) {
            800
        } else {
            1600
        };
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                rgb.push(anchor.sample(f, left + 2 * x + 1, 2 * y + 1));
            }
        }
        Self { rgb }
    }
}

// The visible pixels of a UI control need not fill its rectangle. Skip its
// transparent centre (including the skill or a different preview below it).
struct Patch {
    w: i32,
    h: i32,
    samples: Vec<(usize, [u8; 3])>,
    gate: [(usize, [u8; 3]); 4],
}
fn difference(a: [u8; 3], b: [u8; 3]) -> u32 {
    u32::from(a[0].abs_diff(b[0])) + u32::from(a[1].abs_diff(b[1])) + u32::from(a[2].abs_diff(b[2]))
}
impl Patch {
    fn new(key: &str, w: i32, h: i32, center_only: bool) -> Option<Self> {
        use image::imageops::{resize, FilterType};
        let img = image::load_from_memory(scene_symbols::bytes(key)?)
            .ok()?
            .to_rgba8();
        let img = resize(&img, w as u32, h as u32, FilterType::Triangle);
        let step = (w.min(h) / 21).max(1) as u32;
        let mut samples = Vec::new();
        for (x, y, p) in img.enumerate_pixels() {
            if x % step != step / 2 || y % step != step / 2 || p[3] < 145 {
                continue;
            }
            if center_only
                && (x.abs_diff(w as u32 / 2) > w as u32 * 3 / 10
                    || y.abs_diff(h as u32 / 2) > h as u32 * 3 / 10)
            {
                continue;
            }
            let dx = (x as f32 / w as f32 - 0.5).abs();
            let dy = (y as f32 / h as f32 - 0.5).abs();
            // Preview art, unit names and buttons cover the middle. Only the
            // surrounding rim belongs to the underlying selection texture.
            if key == "scene-578057005" && dx * dx + dy * dy < 0.157 {
                continue;
            }
            if key == "scene-1081803986" && dx < 0.46 && dy < 0.425 {
                continue;
            }
            if key.starts_with("skill-") && dx * dx + dy * dy > 0.105 {
                continue;
            }
            let rgb = std::array::from_fn(|i| {
                ((p[i] as u16 * p[3] as u16 + 32 * (255 - p[3] as u16)) / 255) as u8
            });
            samples.push((y as usize * WIDTH + x as usize, rgb));
        }
        if samples.len() < 12 {
            return None;
        }
        let strength = |c: [u8; 3]| u16::from(c[0]) + u16::from(c[1]) + u16::from(c[2]);
        // Inspect the two lightest and two darkest independent quadrants
        // first. All opaque probes, including the other corners, decide.
        let gate = std::array::from_fn(|n| {
            let it = samples.iter().filter(|(off, _)| {
                if n < 2 {
                    (*off % WIDTH >= w as usize / 2) == (n == 0)
                } else {
                    (*off / WIDTH >= h as usize / 2) == (n == 2)
                }
            });
            let best = if n < 2 {
                it.max_by_key(|p| strength(p.1))
            } else {
                it.min_by_key(|p| strength(p.1))
            };
            best.copied().unwrap_or(samples[n])
        });
        Some(Self {
            w,
            h,
            samples,
            gate,
        })
    }
    fn at(&self, f: &Sheet, x: i32, y: i32, threshold: f32) -> Option<Hit> {
        let (x0, y0) = (x - self.w / 2, y - self.h / 2);
        if x0 < 0 || y0 < 0 || x0 + self.w > WIDTH as i32 || y0 + self.h > HEIGHT as i32 {
            return None;
        }
        let start = x0 as usize + y0 as usize * WIDTH;
        let mut gate_cost = 0;
        for &(off, c) in &self.gate {
            gate_cost += difference(c, f.rgb[start + off]);
            if gate_cost > 600 {
                return None;
            }
        }
        let mut error = 0u32;
        let budget = (self.samples.len() as f32 * 765. * (1. - threshold)) as u32;
        for &(off, c) in &self.samples {
            error += difference(c, f.rgb[start + off]);
            if error > budget {
                return None;
            }
        }
        // Also require actual contrast and structure. Dark textures alone
        // can have very little absolute error even on an empty black field.
        let mut sums = [0i64; 5];
        for &(off, c) in &self.samples {
            let luma = |p: [u8; 3]| i64::from(p[0]) + i64::from(p[1]) + i64::from(p[2]);
            let (a, b) = (luma(c), luma(f.rgb[start + off]));
            sums[0] += a;
            sums[1] += b;
            sums[2] += a * a;
            sums[3] += b * b;
            sums[4] += a * b;
        }
        let [a, b, aa, bb, ab] = sums;
        let n = self.samples.len() as i64;
        let (l, r) = (aa * n - a * a, bb * n - b * b);
        if l <= 0 || r <= 0 || ((ab * n - a * b) as f32) < 0.62 * (l as f32 * r as f32).sqrt() {
            return None;
        }
        let score = 1. - error as f32 / (765 * self.samples.len()) as f32;
        Some(Hit {
            x,
            y,
            w: self.w,
            h: self.h,
            score,
        })
    }
}

struct Shapes(Vec<Patch>);
impl Shapes {
    fn new(key: &str, sizes: &[(i32, i32)], center_only: bool) -> Self {
        Self(
            sizes
                .iter()
                .filter_map(|&(w, h)| Patch::new(key, w, h, center_only))
                .collect(),
        )
    }
    fn square(key: &str, sizes: &[i32]) -> Self {
        Self::new(
            key,
            &sizes.iter().map(|&s| (s, s)).collect::<Vec<_>>(),
            false,
        )
    }
    fn nearby(&self, f: &Sheet, x: i32, y: i32, drift: i32, threshold: f32) -> Option<Hit> {
        let mut best = None;
        for patch in &self.0 {
            for v in y - drift..=y + drift {
                for u in x - drift..=x + drift {
                    if let Some(hit) = patch.at(f, u, v, best.map_or(threshold, |h: Hit| h.score)) {
                        best = Some(hit);
                    }
                }
            }
        }
        best
    }
    fn find(
        &self,
        f: &Sheet,
        area: [i32; 4],
        step: usize,
        threshold: f32,
        cancel: &dyn Fn() -> bool,
    ) -> Vec<Hit> {
        let [left, top, right, bottom] = area;
        let mut hits: Vec<Hit> = Vec::new();
        for patch in &self.0 {
            for y in (top..bottom).step_by(step) {
                if cancel() {
                    return Vec::new();
                }
                for x in (left..right).step_by(step) {
                    let Some(c) = patch.at(f, x, y, threshold) else {
                        continue;
                    };
                    if let Some(existing) = hits.iter_mut().find(|p| p.near(x, y)) {
                        if existing.score < c.score {
                            *existing = c;
                        }
                    } else {
                        hits.push(c);
                    }
                    // A repeated texture cannot uniquely identify a skill.
                    if hits.len() > 12 {
                        return Vec::new();
                    }
                }
            }
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits
    }
}

const BODY: [i32; 4] = [24, 106, 464, 685];
fn one(mut hits: Vec<Hit>) -> Option<Hit> {
    (hits.len() == 1).then(|| hits.remove(0))
}
fn scene(id: u32) -> String {
    format!("scene-{id}")
}
fn find_goal(f: &Sheet, goal: &Goal, sizes: &[i32], cancel: &dyn Fn() -> bool) -> Option<Hit> {
    let icons = Shapes::square(goal.art.as_ref()?, sizes);
    one(icons.find(f, BODY, 1, 0.935, cancel))
}
fn druid(f: &Sheet, goal: &Goal, cancel: &dyn Fn() -> bool) -> Option<Mark> {
    let hit = find_goal(f, goal, &[41, 39, 43], cancel)?;
    let selected = Shapes::square(&scene(3203525655), &[54, 52, 56]);
    let met = selected.nearby(f, hit.x, hit.y, 2, 0.88).is_some();
    Some(hit.mark(met.then_some(true)))
}
fn rogue(f: &Sheet, goal: &Goal, cancel: &dyn Fn() -> bool) -> Option<Mark> {
    let hit = find_goal(f, goal, &[42, 43, 40], cancel)?;
    let rim = Shapes::square(&scene(3273279926), &[60, 58, 62]);
    let framing = rim.nearby(f, hit.x, hit.y, 2, 0.902)?;
    let active = Shapes::new(&scene(2097220756), &[(330, 84), (330, 87)], false);
    let met = active.nearby(f, framing.x, framing.y, 8, 0.934).is_some();
    Some(hit.mark(met.then_some(true)))
}
fn oath(f: &Sheet, goal: &Goal, cancel: &dyn Fn() -> bool) -> Option<Mark> {
    let key = match goal.key.as_str() {
        "Paladin_Oath_Zealot" => 746137402,
        "Paladin_Oath_Juggernaut" => 850311,
        "Paladin_Oath_Judgement" => 1487274736,
        "Paladin_Oath_Angel" => 3127538644,
        _ => return None,
    };
    let icon = find_goal(f, goal, &[83, 82, 84], cancel)?;
    // These four portraits belong to mutually exclusive IsZealot,
    // IsJuggernaut, IsJudicator and IsDisciple controls. A focus glow on
    // a button has no bearing on the selection.
    let portrait = Shapes::new(
        &scene(key),
        &[
            (396, 396),
            (410, 410),
            (420, 420),
            (432, 432),
            (450, 450),
            (468, 468),
        ],
        true,
    );
    let shown = portrait.find(f, [198, 198, 285, 492], 3, 0.895, cancel);
    Some(icon.mark(one(shown).map(|_| true)))
}
fn necromancer(f: &Sheet, goal: &Goal, cancel: &dyn Fn() -> bool) -> Option<Mark> {
    let icon = find_goal(f, goal, &[62, 64, 60, 58], cancel)?;
    let row = Shapes::new(&scene(1081803986), &[(420, 132)], false);
    let selected = row.find(f, [210, icon.y - 30, 271, icon.y + 31], 1, 0.93, cancel);
    let Some(plate) = one(selected) else {
        return Some(icon.mark(None));
    };
    // Both upgrade buttons must be recognizable, in the same active row,
    // and exactly one of all three options must carry selected artwork.
    let area = [plate.x - 105, plate.y - 56, plate.x + 185, plate.y + 57];
    let bright = Shapes::square(&scene(596645597), &[35, 36]).find(f, area, 1, 0.94, cancel);
    let dark = Shapes::square(&scene(1206385456), &[35, 36]).find(f, area, 1, 0.953, cancel);
    let sacrifice =
        Shapes::square(&scene(672737879), &[51, 50, 52]).find(f, area, 1, 0.915, cancel);
    let action = goal.key.rsplit_once('_')?.1;
    let result = match (bright.as_slice(), dark.as_slice(), sacrifice.as_slice()) {
        ([chosen], [other], [])
            if chosen.y.abs_diff(other.y) < 5
                && (32..=105).contains(&chosen.x.abs_diff(other.x)) =>
        {
            let is_a = chosen.x < other.x;
            Some((action == "UpgradeA" && is_a) || (action == "UpgradeB" && !is_a))
        }
        ([], [a, b], [sac]) if a.y.abs_diff(b.y) < 5 && sac.x > a.x.max(b.x) => {
            Some(action == "Sacrifice")
        }
        _ => None,
    };
    Some(icon.mark(result))
}
fn sorcerer(f: &Sheet, goal: &Goal, cancel: &dyn Fn() -> bool) -> Option<Mark> {
    let icons = Shapes::square(goal.art.as_ref()?, &[36, 38, 39]);
    let rim = Shapes::new(&scene(3171812288), &[(48, 48), (48, 60)], false);
    let mut witnessed = icons
        .find(f, BODY, 1, 0.924, cancel)
        .into_iter()
        .filter(|hit| {
            // A copy in the normal action bar or spell list is not an enchant.
            let Some(edge) = rim.nearby(f, hit.x, hit.y + 6, 5, 0.91) else {
                return false;
            };
            let decor = Shapes::new(&scene(2417668967), &[(45, 57), (46, 57)], false);
            decor.nearby(f, edge.x, edge.y, 4, 0.919).is_some()
        });
    let first = witnessed.next()?;
    witnessed.next().is_none().then_some(first.mark(Some(true)))
}
fn spiritborn(f: &Sheet, goal: &Goal, cancel: &dyn Fn() -> bool) -> Option<Mark> {
    // The preview stack is separate from the four radio buttons. Never
    // equate a highlighted animal in the picker with either assigned role.
    let frame = Shapes::new(&scene(578057005), &[(59, 58), (58, 58)], false);
    let mut previews = frame.find(f, [44, 114, 436, 627], 1, 0.951, cancel);
    if previews.len() != 2 {
        return None;
    }
    previews.sort_unstable_by_key(|h| h.y);
    if previews[0].x.abs_diff(previews[1].x) > 8 || previews[1].y - previews[0].y < 85 {
        return None;
    }
    let role = match goal.key.rsplit_once('_')?.1 {
        "sun" => 0,
        "moon" => 1,
        _ => return None,
    };
    let point = previews[role];
    let art = Shapes::square(goal.art.as_ref()?, &[42, 44, 46]);
    let selected = art.nearby(f, point.x, point.y, 2, 0.925).is_some();
    Some(point.mark(selected.then_some(true)))
}

fn measure(
    f: &Sheet,
    goals: &[Goal],
    class: CharacterClass,
    cancel: &dyn Fn() -> bool,
) -> Evidence {
    use CharacterClass::*;
    let mut view = Evidence::default();
    for (m, goal) in view.marks.iter_mut().zip(goals) {
        if cancel() {
            return Evidence::default();
        }
        *m = match class {
            Druid => druid(f, goal, cancel),
            Rogue => rogue(f, goal, cancel),
            Paladin => oath(f, goal, cancel),
            Necromancer => necromancer(f, goal, cancel),
            Spiritborn => spiritborn(f, goal, cancel),
            Sorcerer => sorcerer(f, goal, cancel),
            Barbarian | Warlock => None,
        };
    }
    view
}

struct Snapshot {
    owner: CharacterClass,
    scene: Scene,
    input: PanelInput,
    size: (usize, usize),
    goals: Arc<Vec<Goal>>,
    sample: Vec<[u8; 3]>,
}
impl Snapshot {
    fn current(
        &self,
        class: CharacterClass,
        context: (Scene, PanelInput),
        size: (usize, usize),
        plan: &Plan,
    ) -> bool {
        self.owner == class
            && (self.scene, self.input) == context
            && self.size == size
            && Arc::ptr_eq(&self.goals, &plan.goals)
    }
}

#[derive(Default)]
pub(crate) struct Reader {
    background: Option<Background<Evidence>>,
    snapshot: Option<Snapshot>,
    due: Option<Instant>,
    view: Evidence,
}
impl Reader {
    /// Finish only the work for this original. Polling the worker does not
    /// submit another capture or turn a still into a second page vote.
    #[cfg(test)]
    pub(crate) fn inspect_once(
        f: &Frame<'_>,
        plan: &Plan,
        class: CharacterClass,
        context: (Scene, PanelInput),
    ) -> Evidence {
        let mut reader = Self::default();
        let start = Instant::now();
        let mut fresh = true;
        loop {
            let view = reader.update(f, plan, Some(class), context, fresh, Instant::now());
            if reader.snapshot.is_none() {
                return view;
            }
            let worker = reader
                .background
                .as_ref()
                .expect("missing class option reader");
            if reader.due.is_none() && worker.ready() {
                return view;
            }
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "class options timeout"
            );
            fresh = false;
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn clear(&mut self) {
        if self.snapshot.take().is_some() {
            if let Some(bg) = &mut self.background {
                bg.invalidate();
            }
        }
        self.due = None;
        self.view = Evidence::default();
    }
    pub fn update(
        &mut self,
        f: &Frame<'_>,
        plan: &Plan,
        class: Option<CharacterClass>,
        context: (Scene, PanelInput),
        fresh: bool,
        now: Instant,
    ) -> Evidence {
        let (scene, input) = context;
        let Some(class) = class.filter(|&owner| {
            !plan.goals.is_empty()
                && ui_layout::valid(f)
                && match scene {
                    Scene::SkillTree(_) | Scene::Assignment => owner == CharacterClass::Sorcerer,
                    Scene::Mechanic(guide) => owner == guide && owner != CharacterClass::Sorcerer,
                    _ => false,
                }
        }) else {
            self.clear();
            return Evidence::default();
        };
        let centered = scene == Scene::Assignment;
        let anchor = if centered {
            Anchor::Center
        } else {
            Anchor::Right
        };
        // A selection or layout change can occur on a cached WGC frame.
        // Revoke before polling, even if the sampled colors did not change.
        let size = (f.width, f.height);
        let current = self
            .snapshot
            .as_ref()
            .filter(|s| s.current(class, context, size, plan));
        if fresh || current.is_none() {
            let sample = || {
                let left = if centered { 800 } else { 1600 };
                (200..1370).step_by(9).flat_map(move |y| {
                    (left + 40..left + 940)
                        .step_by(9)
                        .map(move |x| anchor.sample(f, x, y))
                })
            };
            let changed = current.is_none_or(|s| {
                sample()
                    .zip(&s.sample)
                    .filter(|(a, b)| difference(*a, **b) > 110)
                    .take(8)
                    .count()
                    >= 8
            });
            if changed {
                self.clear();
                self.snapshot = Some(Snapshot {
                    owner: class,
                    scene,
                    input,
                    size,
                    goals: Arc::clone(&plan.goals),
                    sample: sample().collect(),
                });
                self.due = Some(now + Duration::from_millis(30));
            }
        }
        if self.background.is_none() {
            self.background = Background::new("class-options").ok();
        }
        let Some(bg) = self.background.as_mut() else {
            return self.view;
        };
        if let Some(result) = bg.poll() {
            self.view = result;
        }
        if bg.ready() && self.due.is_some_and(|t| now >= t) {
            self.due = None;
            let sheet = Sheet::new(f, anchor);
            let goals = Arc::clone(&plan.goals);
            bg.submit(move |ticket: &Ticket| {
                let mut measured = measure(&sheet, &goals, class, &|| ticket.cancelled());
                if centered {
                    for m in measured.marks.iter_mut().flatten() {
                        m.rect.x -= 800;
                    }
                }
                measured
            });
        }
        self.view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn panel_context_never_crosses_input_layout_or_goal_identity() {
        let plan = Plan::default();
        let snapshot = Snapshot {
            owner: CharacterClass::Sorcerer,
            scene: Scene::SkillTree(crate::matcher::ViewKind::Panel),
            input: PanelInput::KeyboardMouse,
            size: (2560, 1440),
            goals: Arc::clone(&plan.goals),
            sample: Vec::new(),
        };
        let view = (snapshot.scene, snapshot.input);
        let hero = snapshot.owner;
        let size = snapshot.size;
        assert!(snapshot.current(hero, view, size, &plan));
        assert!(!snapshot.current(hero, view, size, &Plan::default()));
        assert!(!snapshot.current(CharacterClass::Rogue, view, size, &plan));
        assert!(!snapshot.current(hero, view, (1920, 1080), &plan));
        assert!(!snapshot.current(hero, (view.0, PanelInput::Xbox), size, &plan));
        for page in [
            Scene::SkillTree(crate::matcher::ViewKind::Fullscreen),
            Scene::Assignment,
        ] {
            assert!(!snapshot.current(hero, (page, view.1), size, &plan));
        }
    }

    fn goal(key: &str) -> Goal {
        Goal {
            key: key.to_string(),
            enchant_node: None,
            name: String::new(),
            art: Some(if key.starts_with("sorcerer_") {
                "skill-1899926082".to_string()
            } else {
                scene(scene_symbols::power(key).unwrap())
            }),
        }
    }
    fn blank() -> RgbaImage {
        RgbaImage::from_pixel(WIDTH as u32, HEIGHT as u32, Rgba([39, 36, 33, 255]))
    }
    fn paint(bg: &mut RgbaImage, key: &str, x: i32, y: i32, w: i32, h: i32) {
        use image::imageops::{overlay, resize, FilterType};
        let art = image::load_from_memory(scene_symbols::bytes(key).unwrap())
            .unwrap()
            .to_rgba8();
        overlay(
            bg,
            &resize(&art, w as u32, h as u32, FilterType::Triangle),
            (x - w / 2) as i64,
            (y - h / 2) as i64,
        );
    }
    fn sheet(bg: &RgbaImage) -> Sheet {
        Sheet {
            rgb: bg.pixels().map(|p| [p[0], p[1], p[2]]).collect(),
        }
    }
    fn read(bg: &RgbaImage, c: CharacterClass, g: &Goal) -> Option<bool> {
        measure(&sheet(bg), std::slice::from_ref(g), c, &|| false).marks[0].map(Mark::matched)
    }
    #[test]
    fn an_icon_alone_never_confirms_an_option_and_conflicting_icons_are_not_guessed() {
        use CharacterClass::*;
        let g = goal("Druid_Passive_Deer_01");
        let mut bg = blank();
        assert_eq!(read(&bg, Druid, &g), None);
        paint(&mut bg, g.art.as_ref().unwrap(), 183, 145, 41, 41);
        assert_eq!(read(&bg, Druid, &g), Some(false));
        paint(&mut bg, &scene(3203525655), 183, 145, 54, 54);
        assert_eq!(read(&bg, Druid, &g), Some(true));
        paint(&mut bg, g.art.as_ref().unwrap(), 183, 241, 41, 41);
        assert_eq!(read(&bg, Druid, &g), None);
    }
    #[test]
    fn correct_oath_button_and_background_are_both_required() {
        use CharacterClass::Paladin;
        let g = goal("Paladin_Oath_Angel");
        let mut bg = blank();
        paint(&mut bg, g.art.as_ref().unwrap(), 190, 630, 83, 83);
        paint(&mut bg, &scene(746137402), 240, 324, 420, 420);
        assert_eq!(read(&bg, Paladin, &g), Some(false));
        paint(&mut bg, &scene(3127538644), 240, 324, 420, 420);
        assert_eq!(read(&bg, Paladin, &g), Some(true));
    }
    #[test]
    fn rogue_selector_is_required_in_addition_to_the_spec_icon() {
        let g = goal("Power_Rogue_Talent_Mechanic_T1_N2");
        let mut bg = blank();
        paint(&mut bg, &scene(3273279926), 240, 322, 60, 60);
        paint(&mut bg, g.art.as_ref().unwrap(), 240, 322, 42, 42);
        assert_ne!(read(&bg, CharacterClass::Rogue, &g), Some(true));
        paint(&mut bg, &scene(2097220756), 240, 322, 330, 84);
        assert_eq!(read(&bg, CharacterClass::Rogue, &g), Some(true));
    }
    #[test]
    fn spirit_hall_checks_both_roles_independently() {
        let g = goal("jaguar_sun");
        let mut bg = blank();
        for (y, animal) in [(233, "jaguar_sun"), (440, "eagle_moon")] {
            paint(&mut bg, &scene(578057005), 212, y, 59, 58);
            paint(&mut bg, goal(animal).art.as_ref().unwrap(), 212, y, 44, 44);
        }
        assert_eq!(read(&bg, CharacterClass::Spiritborn, &g), Some(true));
        assert_eq!(
            read(&bg, CharacterClass::Spiritborn, &goal("jaguar_moon")),
            Some(false)
        );
    }
    #[test]
    fn an_action_bar_spell_is_not_enchanted_without_both_slot_controls() {
        let g = goal("sorcerer_flame_shield");
        let mut bg = blank();
        paint(&mut bg, g.art.as_ref().unwrap(), 240, 422, 36, 36);
        assert_eq!(read(&bg, CharacterClass::Sorcerer, &g), None);
        paint(&mut bg, &scene(3171812288), 240, 428, 48, 60);
        paint(&mut bg, &scene(2417668967), 240, 428, 45, 57);
        assert_eq!(read(&bg, CharacterClass::Sorcerer, &g), Some(true));
    }
    #[test]
    fn book_of_dead_does_not_confuse_hovered_upgrade_and_sacrifice() {
        let g = goal("Necromancer_SkeletonWarrior_Skirmisher_Passive_UpgradeA");
        let mut bg = blank();
        paint(&mut bg, &scene(1081803986), 240, 244, 420, 132);
        paint(&mut bg, g.art.as_ref().unwrap(), 93, 244, 60, 60);
        paint(&mut bg, &scene(1206385456), 252, 254, 35, 35);
        paint(&mut bg, &scene(1206787796), 192, 254, 35, 35);
        assert_ne!(read(&bg, CharacterClass::Necromancer, &g), Some(true));
        paint(&mut bg, &scene(596645597), 192, 254, 35, 35);
        assert_eq!(read(&bg, CharacterClass::Necromancer, &g), Some(true));
        paint(&mut bg, &scene(672737879), 360, 247, 51, 51);
        assert_ne!(read(&bg, CharacterClass::Necromancer, &g), Some(true));
    }
}
