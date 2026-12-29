//! Guide positions match the desktop wheel. Keep holes, including a missing
//! central seal. A check is bound to the physical socket that supplied it.
use crate::{build_data::BuildData, paragon::Frame, ui_layout::Anchor};
mod insignia;

pub(crate) const SLOTS: [(i32, i32); 7] = [
    (2087, 512),
    (2087, 317),
    (2265, 415),
    (2265, 615),
    (2087, 712),
    (1909, 615),
    (1909, 415),
];
// Icon centers. The text is below each icon and outside the game sockets.
pub(crate) const LABELS: [(i32, i32); 7] = [
    (2161, 429),
    (2087, 160),
    (2425, 411),
    (2425, 616),
    (2087, 833),
    (1784, 616),
    (1784, 411),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Goal {
    pub name: String,
    pub icon: u32,
    pub quality: Option<String>,
    pub verified: bool,
}
impl Goal {
    pub fn matches(&self, index: usize, name: &str, quality: Option<&str>, role: &str) -> bool {
        if !self.verified || index >= SLOTS.len() {
            return false;
        }
        if index == 0 {
            // The rolled title cannot override a contradictory seal type.
            return role.ends_with("赫拉迪姆封印") && role == self.name;
        }
        if quality.is_none() || quality != self.quality.as_deref() {
            return false;
        }
        if quality != Some("Set") {
            return name == self.name;
        }
        let Some(member) = self.member() else {
            return false;
        };
        name.rsplit_once('之')
            .is_some_and(|(group, suffix)| !group.is_empty() && suffix == member)
    }
    fn member(&self) -> Option<&str> {
        let (set, suffix) = self.name.rsplit_once('之')?;
        (self.verified
            && self.quality.as_deref() == Some("Set")
            && !set.is_empty()
            && insignia::catalog_member(self.icon) == Some(suffix))
            .then_some(suffix)
    }
}

pub(crate) struct Plan {
    pub slots: [Option<Goal>; 7],
}

impl Plan {
    pub(crate) fn new(build: &BuildData, variant: usize) -> Option<Self> {
        let items = build
            .variants
            .get(variant)?
            .source
            .as_ref()?
            .fields
            .get("charms")?
            .as_array()?;
        if items.len() > 7 {
            return None;
        }
        let slots = std::array::from_fn(|index| {
            let item = build.charm_target(variant, index)?;
            let name = item.definition["name"].as_str()?.trim();
            let icon = u32::try_from(item.definition["icon"].as_u64()?).ok()?;
            if name.is_empty() || name.len() > 192 || name.chars().any(char::is_control) {
                return None;
            }
            Some(Goal {
                name: name.to_owned(),
                icon,
                quality: item.definition["quality"].as_str().map(str::to_owned),
                verified: item.unresolved == 0,
            })
        });
        slots.iter().any(Option::is_some).then_some(Self { slots })
    }
    pub(crate) fn hover(&self, size: (usize, usize), (x, y): (i32, i32)) -> Option<usize> {
        let (w, h) = (size.0 as i32, size.1 as i32);
        let radius = (h as f32 / 1440. * 59.).round() as i32;
        if x < 0 || y < 0 || x >= w || y >= h {
            return None;
        }
        SLOTS.iter().enumerate().position(|(i, &(u, v))| {
            let (cx, cy) = Anchor::Right.xy(w, h, u, v);
            self.slots[i].is_some() && (x - cx).abs() <= radius && (y - cy).abs() <= radius
        })
    }
    #[cfg(test)]
    pub(crate) fn focus(&self, frame: &Frame<'_>, pointer: (i32, i32)) -> Option<usize> {
        self.focus_for(frame, pointer, crate::scene::PanelInput::Outside)
    }

    pub(crate) fn focus_for(
        &self, frame: &Frame<'_>, pointer: (i32, i32), input: crate::scene::PanelInput,
    ) -> Option<usize> {
        use crate::scene::PanelInput;
        if !crate::ui_layout::valid(frame) || input == PanelInput::Uncertain {
            return None;
        }
        let index = if input == PanelInput::Xbox
            || (input == PanelInput::Outside && crate::ui_layout::shoulder_tabs(frame))
        {
            // A resting Windows pointer must never authorize a bag tooltip
            // on controller. Two outlined slots are not a unique selection.
            controller_focus(frame)?
        } else {
            self.hover((frame.width, frame.height), pointer)?
        };
        self.slots[index].as_ref()?;
        let (x, y) = SLOTS[index];
        (index == 0 || !locked(frame, x, y)).then_some(index)
    }

    #[cfg(test)]
    pub(crate) fn read(&self, frame: &Frame<'_>) -> Option<View> {
        self.read_with_evidence(frame, None)
    }

    pub(crate) fn read_with_evidence(
        &self, frame: &Frame<'_>, gpu: Option<crate::capture::Evidence>,
    ) -> Option<View> {
        let tabs = gpu.map_or_else(|| crate::ui_layout::BagTabs::locate(frame), |g| g.bag);
        if !page(frame, selected_tab(tabs)) {
            return None;
        }
        let mut locks = 0;
        for (index, &(x, y)) in SLOTS.iter().enumerate().skip(1) {
            if locked(frame, x, y) {
                locks |= 1 << index;
            }
        }
        let mut view = View { locks, matched: 0, conflicts: 0 };
        for (index, goal) in self.slots.iter().enumerate().skip(1) {
            if view.locked(index) {
                continue;
            }
            if let Some(goal) = goal.as_ref().filter(|g| g.verified) {
                view.observe_member(index, goal, insignia::read(frame, index));
            }
        }
        Some(view)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct View {
    pub(crate) locks: u8,
    pub(crate) matched: u8,
    pub(crate) conflicts: u8,
}
impl View {
    // A covered or ambiguous inscription is unknown. A distinct, positively
    // identified set member contradicts a different member or a unique goal.
    fn observe_member(&mut self, index: usize, goal: &Goal, visible: Option<&str>) {
        if let Some(member) = visible {
            if goal.member() == Some(member) {
                self.matched |= 1 << index;
            } else {
                self.conflicts |= 1 << index;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn members(self, frame: &Frame<'_>) -> [Option<&'static str>; 7] {
        std::array::from_fn(|i| {
            if i == 0 || self.locked(i) { None } else { insignia::read(frame, i) }
        })
    }
    pub fn locked(self, index: usize) -> bool {
        index < SLOTS.len() && self.locks & (1 << index) != 0
    }
    pub fn confirmed(self, index: usize, reading: Option<&crate::affix::AffixView>) -> bool {
        if index >= SLOTS.len() || self.locked(index) || self.conflicts & (1 << index) != 0 {
            return false;
        }
        if let Some(card) = reading.filter(|v| v.talisman_slot == Some(index)) {
            return !card.rows.is_empty();
        }
        self.matched & (1 << index) != 0
    }
    #[cfg(test)]
    fn lock_centers(self) -> impl Iterator<Item = (i32, i32)> {
        SLOTS
            .iter()
            .enumerate()
            .filter_map(move |(i, &(x, y))| self.locked(i).then_some((x + 1, y)))
    }
}

// Two disjoint samples from the native wheel texture and the lock embedded
// in a closed socket. Match the artwork, never the color of the item inside.
const ART: &[u8; 3 * 320 + 2 * 48 * 2] = include_bytes!("../../../data/scene-wheel.bin");
// White outlines use distinct client frames for seal and charm. Require a
// bright rim in every quadrant and darker pixels beyond it. Set auras, item
// art, and the four gold comparison corners cannot count as selection.
pub(crate) fn controller_focus(f: &Frame<'_>) -> Option<usize> {
    if !crate::ui_layout::valid(f) {
        return None;
    }
    let (s, left) = Anchor::Right.mapping(f.width as i32, f.height as i32);
    let bright = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= f.width as i32 || y >= f.height as i32 {
            return false;
        }
        let i = 4 * (y as usize * f.width + x as usize);
        let [b, g, r] = [f.pixels[i], f.pixels[i + 1], f.pixels[i + 2]];
        r.min(g).min(b) >= 146 && r.max(g).max(b) - r.min(g).min(b) < 76
    };
    let mut result = None;
    for (index, &(cx, cy)) in SLOTS.iter().enumerate() {
        let center = index == 0;
        let offset = 960 + usize::from(center) * 96;
        let outline = &ART[offset..offset + 96];
        let x = left + cx as f32 * s;
        let y = (cy as f32 + if center { 3. } else { 3.5 }) * s;
        let matches = |scale: f32| {
            outline.chunks_exact(24).all(|quadrant| {
                quadrant
                    .chunks_exact(2)
                    .filter(|xy| {
                        let u = (xy[0] as f32 - 83.5) * s * scale;
                        let v = (xy[1] as f32 - if center { 127.5 } else { 124.5 })
                            * s
                            * if center { scale } else { 0.65 };
                        let (px, py) = ((x + u).floor() as i32, (y + v).floor() as i32);
                        !bright((x + u * 1.13) as i32, (y + v * 1.13) as i32)
                            && (-1..=1).any(|dy| (-1..=1).any(|dx| bright(px + dx, py + dy)))
                    })
                    .count()
                    >= 8
            })
        };
        let selected = if center {
            [0.67, 0.75, 0.82, 0.90, 1.0].into_iter().any(matches)
        } else {
            matches(0.67)
        };
        if selected && result.replace(index).is_some() {
            return None;
        }
    }
    result
}

// The smith's side drawer moves the whole wheel by three UI pixels.
// The shackle is small enough that the unshifted sample can miss a lock.
fn locked(frame: &Frame<'_>, x: i32, y: i32) -> bool {
    [0, -3]
        .into_iter()
        .any(|dx| artwork(frame, 2, [x - 17 + dx, y - 22, 36, 48]) >= 0.79)
}

fn artwork(f: &Frame<'_>, piece: usize, [x, y, w, h]: [i32; 4]) -> f32 {
    let (scale, offset) = Anchor::Right.mapping(f.width as i32, f.height as i32);
    let mut patches = [[0; 320]; 9];
    for i in 0..320 {
        let u = (offset + (x as f32 + (i % 20) as f32 * w as f32 / 20. + w as f32 / 40.) * scale)
            .floor() as i32;
        let v =
            ((y as f32 + (i / 20) as f32 * h as f32 / 16. + h as f32 / 32.) * scale).floor() as i32;
        if u < 1 || v < 1 || u + 1 >= f.width as i32 || v + 1 >= f.height as i32 {
            return 0.;
        }
        for (j, patch) in patches.iter_mut().enumerate() {
            patch[i] =
                f.pixels[((v as usize + j / 3 - 1) * f.width + u as usize + j % 3 - 1) * 4 + 1];
        }
    }
    let mask = &ART[piece * 320..][..320];
    patches
        .iter()
        .filter_map(|p| crate::ui_layout::correlation(mask, p))
        .fold(0., f32::max)
}

#[cfg(test)]
pub(crate) fn tab(frame: &Frame<'_>) -> bool {
    selected_tab(crate::ui_layout::BagTabs::locate(frame))
}

pub(crate) fn selected_tab(tabs: Option<crate::ui_layout::BagTabs>) -> bool {
    tabs.is_some_and(|tabs| {
        tabs.selected == Some(2) && tabs.scores[1].is_some_and(|s| s >= 0.60)
    })
}

fn lower_fin(f: &Frame<'_>) -> bool {
    // This ornament is on the tab strip, underneath the larger background
    // sprite. It is deliberately independent of the upper wheel probes.
    let mut reference = [0; 128];
    let mut actual = [0; 128];
    for i in 0..128 {
        let bits = [0xc5ee010000000000u64, 0x030f1e3040000000][i / 64];
        reference[i] = if bits >> (i % 64) & 1 != 0 { 255 } else { 0 };
        let [r, g, b] =
            Anchor::Right.sample(f, 2278 + 5 * (8 * (i / 64) + i % 8), 838 + 6 * (i % 64 / 8));
        actual[i] = if r >= 62 && g >= 42 && g < r && 100 * u16::from(b) <= 74 * u16::from(g) {
            255
        } else {
            0
        };
    }
    crate::ui_layout::correlation(&reference, &actual).is_some_and(|s| s >= 0.68)
}

pub(crate) fn page(frame: &Frame<'_>, selected: bool) -> bool {
    if !crate::ui_layout::valid(frame) {
        return false;
    }
    let crown = artwork(frame, 0, [2010, 193, 120, 40]) >= 0.79;
    if !selected && !crown {
        return false;
    }
    let title = {
        let mut actual = [0; 128];
        let mut expected = [0; 128];
        for i in 0..128 {
            let bits = [0x9292969697de7c0cu64, 0xf80808282c48f810][i / 64];
            expected[i] = if bits >> (i % 64) & 1 != 0 { 255 } else { 0 };
            actual[i] = Anchor::Right.sample(
                frame,
                1686 + 3 * (8 * (i / 64) + i % 8),
                26 + 3 * (i % 64 / 8),
            )[1];
        }
        actual
            .chunks_exact(64)
            .all(|block| block.iter().filter(|&&p| p >= 120).count() >= 14)
            && crate::ui_layout::correlation(&expected, &actual).is_some_and(|s| s >= 0.70)
    };
    let fin = || artwork(frame, 1, [2350, 381, 64, 64]) >= 0.81;
    if !title {
        // A full-height equipped card can cover both the title and crown.
        return selected && fin() && (crown || lower_fin(frame));
    }
    (selected && crown) || fin()
}

#[cfg(test)]
mod tests;
