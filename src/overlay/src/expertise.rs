//! Barbarian weapon expertise, zhCN. Right-anchored panel coordinates.
//! The selected technique requires matching *visible* slot and row glyphs.
//! A red row, a white hover ring or a completed progress bar alone proves nothing.
use crate::build_data::{class_mechanics::definition, BuildData};
use crate::character_class::CharacterClass;
use crate::paragon::Frame;

pub(crate) mod soul_shards;
pub(crate) mod mechanics;

type Point = (usize, usize);
type Mask = [u64; 4];
struct Row {
    key: &'static str,
    title: &'static str,
    text: Point,
    inset: Point, // WeaponExpertiseEntry.nLeft/nTop in PanelContent, 679382
    rank: Point, // left of the right-aligned two-digit counter
    badge: Point,
    ink: Mask,
}

// The catalog order is different from the client. These are text samples from
// expertise-side.png, in panel order. No row has a baked-in level or selection.
#[rustfmt::skip]
const ROWS:[Row;7]=[
    Row {key:"Barbarian_WeaponExpertise_1HAxe", title:"单手斧专精", text:(1960,251),
        inset:(128,106),rank:(2272,303),badge:(1869,332),
        ink:[0x0808281e0a0a0614, 0x2202c2ca42824700, 0x41618390fb21a321, 0x54565c5c7f747e24]},
    Row {key:"Barbarian_WeaponExpertise_1HMace", title:"单手锤专精", text:(2020,410),
        inset:(178,239),rank:(2332,463),badge:(1930,492),
        ink:[0x0808281e0a0a0614, 0x824282ea82e2e720, 0x47618393fb27a122, 0x54565c5c7f747e24]},
    Row {key:"Barbarian_WeaponExpertise_1HSword", title:"单手剑专精", text:(2058,574),
        inset:(210,375),rank:(2371,626),badge:(1968,654),
        ink:[0x0808281e0a0a0614, 0x22c282ea8202c740, 0x42608191f921a122, 0x54565c5c7f747e24]},
    Row {key:"Barbarian_WeaponExpertise_2HAxe", title:"双手斧专精", text:(2073,734),
        inset:(222,509),rank:(2385,787),badge:(1982,816),
        ink:[0x203e161006243e00, 0x2202c2ca42824700, 0x41618390fb21a321, 0x54565c5c7f747e24]},
    Row {key:"Barbarian_WeaponExpertise_2HPolearm", title:"长柄武器专精", text:(2059,899),
        inset:(210,646),rank:(2371,951),badge:(1968,979),
        ink:[0x8296c888a0849082, 0x28e86aed4c0ee408, 0xe2e1f99121fbeb01, 0x10982024fe08a808]},
    Row {key:"Barbarian_WeaponExpertise_2HSword", title:"双手剑专精", text:(2020,1060),
        inset:(178,780),rank:(2332,1112),badge:(1930,1140),
        ink:[0x203e161006243e00, 0x22c282ea8202c740, 0x42608191f921a122, 0x54565c5c7f747e24]},
    Row {key:"Barbarian_WeaponExpertise_2HMace", title:"双手锤专精", text:(1960,1222),
        inset:(128,915),rank:(2272,1274),badge:(1870,1302),
        ink:[0x203e161006243e00, 0x824282ea82e2e720, 0x47618393fb27a122, 0x54565c5c7f747e24]},
];
const HEADING: Mask = [0x0067262e14105010, 0x0048480810284878, 0x000101434040e181, 0x8081c0828084c780];
const TECHNIQUE: Mask = [0xc36e263e14ff5010, 0xeaeaefc4fe6aeaea, 0x94c4e4a6c4444444, 0x81041c08e9485d00];
#[rustfmt::skip]
const RANKS:[(u8,Mask,[u64;3]);5]=[
    (0,[0x8022222222223600,0x0080818082a0c400,0x008888888888d800,0],
       [0x0000008080808000,0x00007363e1e16333,0]),
    (1,[0x8008080808080800,0x0080818082a0c400,0x008888888888d800,0],
       [0,0x003e1c1c1c1c1c1c,0]),
    (4,[0x8020222424081000,0x0080818082a0c400,0x008888888888d800,0],
       [0x0000004080000000,0x003c1c1c1d1e1c18,0]),
    (7,[0x8008081010202200,0x0080818082a0c400,0x008888888888d800,0],
       [0x0000000000004080,0x0007060e0c18003f,0]),
    (10,[0x0008888888880800,0x0049109010100900,0x0020202020212000,0x0024424242422400],
       [0x00f8707070707070,0x00c07030303070c0,0x00060c1c1c1c0c06]),
];

fn pixel(f: &Frame<'_>, x: usize, y: usize) -> [u8; 3] {
    crate::ui_layout::Anchor::Right.sample(f,x,y)
}

fn white([r, g, b]: [u8; 3]) -> bool {
    b >= 132 && g >= 143 && r >= 155
}
fn amber([r, g, b]: [u8; 3]) -> bool {
    r > 75 && r.saturating_sub(g) > 39 && r.saturating_sub(b) > 49
}
fn pale([r, g, b]: [u8; 3]) -> bool {
    b > 104 && r.saturating_sub(b) < 47 && g.saturating_sub(b) < 32
}

// One u64 per 8×8 block, from left to right. A sampled change in a letter
// invalidates that row without turning a different row into the target.
fn mask<const N: usize>(
    f: &Frame<'_>,
    (x, y): Point,
    (dx, dy): Point,
    ink: impl Fn([u8; 3]) -> bool,
) -> [u64; N] {
    std::array::from_fn(|block| {
        let mut bits = 0;
        for i in 0..64 {
            bits |= (ink(pixel(f, x + dx * (block * 8 + i % 8), y + dy * (i / 8))) as u64) << i;
        }
        bits
    })
}

fn distance<const N: usize>(a: [u64; N], b: [u64; N]) -> u32 {
    a.iter().zip(b).map(|(a, b)| (a ^ b).count_ones()).sum()
}

pub(crate) fn page(f: &Frame<'_>) -> bool {
    // Reject other pages before sampling any text.
    crate::ui_layout::valid(f)
        && crate::ui_layout::mechanic_selected(f)
        && crate::ui_layout::Anchor::Right.lettering(f, (2019, 123), (4, 4), &HEADING, true) >= 0.68
        && (crate::ui_layout::Anchor::Right.lettering(f, (1747, 634), (3, 3), &TECHNIQUE, false) >= 0.68
            || (crate::ui_layout::shoulder_tabs(f) && ROWS.iter().filter(|row| row.visible(f)).take(3).count()==3))
}

// Correlate sparse text masks with the original green channel. Translate
// the sample lattice in *client* pixels, never shift a whole panel or the
// input image. A blank or clipped label cannot certify a level.
fn lettering<const N: usize>(
    f: &Frame<'_>,
    (x, y): Point,
    (dx, dy): Point,
    target: [u64; N],
) -> f32 {
    let (scale, left) = crate::ui_layout::Anchor::Right.mapping(f.width as i32, f.height as i32);
    let u = |i: usize| (left + (x as f32 + 0.5 + (i * dx) as f32) * scale).floor() as i32;
    let v = |j: usize| ((y as f32 + 0.5 + (j * dy) as f32) * scale).floor() as i32;
    if u(0) < 2 || v(0) < 2 || u(N * 8 - 1) + 2 >= f.width as i32 || v(7) + 2 >= f.height as i32 {
        return 0.;
    }
    let mut best = 0f32;
    let mut actual = [0u8; 256];
    let mut expected = [0u8; 256];
    let n = N * 64;
    for (i, a) in expected[..n].iter_mut().enumerate() {
        *a = 255 * ((target[i / 64] >> (i % 64)) & 1) as u8;
    }
    for oy in -2..=2 {
        for ox in -2..=2 {
            for (i, a) in actual[..n].iter_mut().enumerate() {
                let x = u((i / 64) * 8 + i % 8) + ox;
                let y = v((i / 8) % 8) + oy;
                *a = f.pixels[4 * (y as usize * f.width + x as usize) + 1];
            }
            if let Some(score) = crate::ui_layout::correlation(&expected[..n], &actual[..n]) {
                best = best.max(score);
            }
        }
    }
    best
}

impl Row {
    fn visible(&self, f: &Frame<'_>) -> bool {
        lettering(f, self.text, (4, 3), self.ink) >= 0.68
            || distance(mask(f, self.text, (4, 3), white), self.ink) <= 4
            // Untrained rows have a dim label. Require the same lettering
            // plus two independent zeroes, never a dim or hidden label alone.
            || (self.level(f) == Some(0)
                && distance(mask(f, self.text, (4, 3), |[r, g, b]| {
                    r >= 100 && g >= 88 && b >= 77
                }), self.ink) <= 4)
    }

    fn level(&self, f: &Frame<'_>) -> Option<u8> {
        // The suffix /10 stays aligned while the numerator grows by 12 px.
        // The separate icon badge moves at most one pixel when centered.
        let counter = |x| mask(f, (x, self.rank.1), (2, 3), |[r, g, _]| r >= 105 && g >= 105);
        let numbers = [counter(self.rank.0 + 12), counter(self.rank.0)];
        let (x, y) = self.badge;
        let mut candidates = RANKS.iter().filter(|(level, n, b)| {
            distance(numbers[usize::from(*level == 10)], *n) <= 2
                && (y - 1..=y + 1).any(|v| (x - 1..=x + 1).any(|u| {
                    distance(mask(f, (u, v), (1, 2), white), *b) <= 2
                }))
        });
        if let Some(first)=candidates.next(){
            return candidates.next().is_none().then_some(first.0);
        }
        // A fractional scale can change many binary samples at once. Require
        // independent support from the text and badge and reject close ranks.
        // /10 alone is common to every row. A single-digit number cannot use
        // the trailing zero of a full bar as a substitute for its badge.
        let mut best=None;
        let mut top=0.;
        let mut second=0f32;
        for &(rank,digits,badge) in &RANKS {
            let x=self.rank.0+if rank==10{0}else{12};
            let a=lettering(f,(x,self.rank.1),(2,3),digits);
            if a<0.5 {continue;}
            let b=lettering(f,self.badge,(1,2),badge);
            let score=(a+b)*0.5;
            if score>top {
                second=top;
                top=score;
                best=(a>=0.60 && b>=0.72).then_some(rank);
            } else {second=second.max(score);}
        }
        best.filter(|_|top-second>=0.055)
    }
}

// WeaponExpertise (679382). 754 units from the right edge to PanelContent.
// The stack is left-inset 22 and 190 wide. The technique label auto-sizes,
// so its display centre is a search seed, not a pixel-perfect placement.
fn centre(f: &Frame<'_>, x: i32, y: i32) -> (i32, i32) {
    let px = |n: i32| (n as f32 * f.height as f32 / 1200.).round() as i32;
    (f.width as i32 + px(x - 754), px(y + 70))
}
fn colour(f: &Frame<'_>, x: i32, y: i32) -> Option<[u8; 3]> {
    if x < 0 || y < 0 || x >= f.width as i32 || y >= f.height as i32 {
        return None;
    }
    let p = &f.pixels[(y as usize * f.width + x as usize) * 4..];
    Some([p[2], p[1], p[0]])
}
fn warm(f: &Frame<'_>, (x, y): (i32, i32), dx: i32, dy: i32) -> bool {
    let scale = |n: i32| (n as f32 * f.height as f32 / 1200.).round() as i32;
    let mut count = 0;
    for i in [-3, 0, 3] {
        for j in [-3, 0, 3] {
            count +=
                usize::from(colour(f, x + scale(dx + i), y + scale(dy + j)).is_some_and(amber));
        }
    }
    count >= 6
}
fn filled(f: &Frame<'_>, pos: (i32, i32)) -> bool {
    [-22, 22].into_iter().all(|dx| warm(f, pos, dx, 12))
}
fn same_glyph(f: &Frame<'_>, slot: (i32, i32), row: (i32, i32)) -> bool {
    // 130-unit IconSelected and SelectedWeaponIcon share the same sprite.
    // Check the pale strokes AND the continuous texture at the same shift.
    let scale = |n: i32| (n as f32 * f.height as f32 / 1200.).round() as i32;
    let (w, h) = (scale(24), scale(28));
    let step = scale(2).max(1) as usize;
    let mut samples = Vec::new();
    for y in (-h..h).step_by(step) {
        for x in (-w..w).step_by(step) {
            let Some(a) = colour(f, slot.0 + x, slot.1 + y) else {
                return false;
            };
            samples.push((x, y, pale(a), a[2]));
        }
    }
    let visible = samples.iter().filter(|s| s.2).count();
    if visible * 12 < samples.len() || visible * 2 > samples.len() {
        return false;
    }
    let reference = samples.iter().map(|s| s.3).collect::<Vec<_>>();
    let mut actual = Vec::with_capacity(samples.len());
    // Include the different vertical offsets of the two icons (-6 vs -5)
    // and independent snapping of the stack and its auto-sized label.
    let gap = scale(4).max(2);
    for dy in -gap..=gap {
        for dx in -2..=2 {
            let (mut union, mut common) = (visible, 0usize);
            actual.clear();
            for &(x, y, lit, _) in &samples {
                let Some(b) = colour(f, row.0 + x + dx, row.1 + y + dy) else {
                    return false;
                };
                if pale(b) {
                    if lit {
                        common += 1;
                    } else {
                        union += 1;
                    }
                }
                actual.push(b[2]);
            }
            if common * 100 >= union * 75
                && crate::ui_layout::correlation(&reference, &actual).is_some_and(|n| n >= 0.86)
            {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
pub(crate) fn replay_rows(f: &Frame<'_>) -> Option<serde_json::Value> {
    page(f).then(||serde_json::json!({"selected":selected(f),"rows":ROWS.iter().map(|r|(r.visible(f),r.level(f))).collect::<Vec<_>>()}))
}
fn selected(f: &Frame<'_>) -> Option<usize> {
    let slot = centre(f, 22 + 190 / 2, 569);
    if !filled(f, slot) {
        return None;
    }
    let mut hits = ROWS.iter().enumerate().filter(|(_, row)| {
        let (x, y) = row.inset;
        let icon = centre(f, x as i32 + 60, y as i32 + 60);
        filled(f, icon) && warm(f, icon, 217, 0) && row.visible(f) && same_glyph(f, slot, icon)
    });
    let (i, _) = hits.next()?;
    hits.next().is_none().then_some(i)
}

// On WeaponExpertise (679382), ToolTip.barbarian_expertise (4046) can
// place its title or effect text under the side badge. Look for a line of
// narrow, high-contrast pale strokes in either badge rectangle. The text
// can be visible before the full card frame. This is a drawing veto only,
// independent of the technique slot, the focused row and the rank.
fn covers_text(f: &Frame<'_>, rect: crate::matcher::RectI) -> bool {
    let (w, h) = (f.width as i32, f.height as i32);
    let anchor = crate::ui_layout::Anchor::Right;
    let (left, top) = anchor.xy(w, h, rect.x, rect.y);
    let (right, bottom) = anchor.xy(w, h, rect.x + rect.w, rect.y + rect.h);
    let step = (3. * anchor.mapping(w, h).0).round().max(1.) as i32;
    if left < step || top < 0 || right + step > w || bottom > h {
        return true;
    }
    let mut lines = 0;
    for y in top..bottom {
        let mut next = left;
        let mut strokes = 0;
        let row = &f.pixels[y as usize * f.width * 4..];
        for x in left..right {
            if x < next {
                continue;
            }
            let p = x as usize * 4;
            let [b, g, r] = [row[p], row[p + 1], row[p + 2]];
            let gap = 4 * step as usize;
            let edge = row[p + 1 - gap].max(row[p + 1 + gap]);
            if (pale([r, g, b]) || white([r, g, b])) && u16::from(g) * 2 > u16::from(edge) * 3 {
                next = x + 2 * step;
                strokes += 1;
                if strokes >= 4 {
                    break;
                }
            }
        }
        if strokes >= 4 {
            lines += 1;
            if lines >= step {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct View {
    target: usize,
    selected: Option<usize>,
    level: Option<u8>,
    pub(crate) badge_visible: bool,
}

impl View {
    #[cfg(test)]
    pub(crate) fn replay(self) -> serde_json::Value {
        serde_json::json!({
            "target": ROWS[self.target].key,
            "current": self.selected.map(|i| ROWS[i].key),
            "selected": self.selected.map(|i| i == self.target),
            "level": self.level,
            "badge_visible": self.badge_visible,
        })
    }

    pub(crate) fn matched(self) -> bool {
        self.selected == Some(self.target)
    }

    pub(crate) fn line(self) -> (i32, i32, i32) {
        let row = &ROWS[self.target];
        (row.text.0 as i32, row.text.1 as i32 + 27, row.title.chars().count() as i32 * 24)
    }

    pub(crate) fn summary(self) -> String {
        let title = ROWS[self.target].title;
        let level = self.level.map_or_else(|| "等级待确认".to_owned(), |n| format!("{n}/10"));
        let status = match self.selected {
            Some(_) if self.matched() => "技巧槽已选".to_owned(),
            Some(i) => format!("技巧槽当前为{}", ROWS[i].title),
            None => "技巧槽待确认".to_owned(),
        };
        format!("攻略 · {title}  |  当前 {level} · {status}")
    }
}

pub(crate) fn read(
    f: &Frame<'_>,
    build: &BuildData,
    index: usize,
    class: Option<CharacterClass>,
) -> Option<View> {
    if class != Some(CharacterClass::Barbarian) || build.class_name != "Barbarian" || !page(f) {
        return None;
    }
    let original = build.variants.get(index)?.source.as_ref()?;
    if build.source.as_ref()?.version != 1
        || original.number != index + 1
        || build.class_catalog["char"] != build.class_name
    {
        return None;
    }
    let [choice] = original.fields.get("expertise")?.as_array()?.as_slice() else { return None };
    let key = choice.as_str()?;
    let definition = definition(&build.class_catalog["expertise"], "Barbarian", key)?;
    let target = ROWS.iter().position(|row| row.key == key && definition["name"] == row.title)?;
    let row = &ROWS[target];
    if !row.visible(f) {
        return None;
    }
    let level = (definition["ranks"] == 10).then(|| row.level(f)).flatten();
    let badge = mechanics::badge_layout(f.width as i32, f.height as i32, 0, row.title);
    let badge_visible = !badge.into_iter().any(|rect| covers_text(f, rect));
    Some(View { target, selected: selected(f), level, badge_visible })
}

// A confirmed character always takes precedence. A unique class-specific
// title can supply a local signal that expires on leaving the panel.
pub(crate) fn confirmed(
    tracked: Option<CharacterClass>,
    scene: crate::scene::Scene,
) -> Option<CharacterClass> {
    tracked.or(match scene {
        crate::scene::Scene::Expertise => Some(CharacterClass::Barbarian),
        crate::scene::Scene::Mechanic(class) => Some(class),
        crate::scene::Scene::SoulShards => Some(CharacterClass::Warlock),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_class::ClassFrame;
    use crate::scene::{self, Scene, SceneTracker};
    use serde_json::{json, Value};

    fn image(name: &str) -> Vec<u8> {
        let mut image =
            image::open(format!("../../test/fixtures/class/expertise-{name}.png")).unwrap().into_rgba8();
        assert_eq!(image.dimensions(), (2560, 1440));
        for pixel in image.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        image.into_raw()
    }

    fn frame(pixels: &[u8]) -> Frame<'_> {
        Frame { pixels, width: 2560, height: 1440 }
    }

    fn build() -> BuildData {
        let source: Value =
            serde_json::from_str(include_str!("../../../test/fixtures/class-mechanics.json")).unwrap();
        let plan = source["plans"].as_array().unwrap().iter().find(|p| p["bd"] == "25BM").unwrap();
        serde_json::from_value::<BuildData>(json!({
            "bd":"25BM","title":"实测","class":"Barbarian",
            "source":{"version":1,"revision":plan["revision"],"catalogs":source["catalogs"],"issues":[]},
            "classCatalog":{"char":"Barbarian","expertise":source["expertise"]},
            "variants":plan["variants"].as_array().unwrap().iter().map(|v|json!({
                "name":"方案","nodes":[],"totalPoints":0,"source":v
            })).collect::<Vec<_>>()
        }))
        .unwrap()
        .with_class_hints()
    }

    #[test]
    fn same_technique_with_and_without_the_selected_tooltip_or_a_second_red_hover_row() {
        let mut b = build();
        assert!(b.has_guidance(&b.variants[4]));
        b.variants[0].source.as_mut().unwrap().fields.insert("expertise".into(), json!([ROWS[0].key]));
        for name in ["side", "current", "axe"] {
            let bytes = image(name);
            let f = frame(&bytes);
            let cf = ClassFrame::new(&bytes, 2560, 1440).unwrap();
            assert!(page(&f), "{name}");
            let observed = scene::classify(&f, cf);
            assert_eq!(observed, Scene::Expertise, "{name}");
            let mut tracker = SceneTracker::default();
            let mut classes = crate::character_class::ClassTracker::default();
            let now = std::time::Instant::now();
            tracker.observe_frame(observed, Some(cf));
            classes.update(cf, now, false);
            assert!(confirmed(classes.confirmed(), tracker.actionable()).is_none());
            tracker.observe_frame(observed, Some(cf));
            classes.update(cf, now + std::time::Duration::from_millis(100), false);
            let class = confirmed(classes.confirmed(), tracker.actionable());
            assert_eq!(class, Some(CharacterClass::Barbarian));
            for (i, expected) in [1, 4, 10, 1, 10, 10, 10].into_iter().enumerate() {
                let row = &ROWS[i];
                assert!(row.visible(&f), "{name} {}", row.title);
                assert_eq!(row.level(&f), Some(expected), "{name} {}", row.title);
            }
            let actual = read(&f, &b, 4, class).unwrap();
            assert_eq!((actual.target, actual.selected, actual.level), (4, Some(4), Some(10)));
            assert!(actual.matched() && actual.summary().contains("技巧槽已选"));
            assert_eq!(actual.line(), (2059, 926, 144));
            // Synthetic author change only. The real 25BM variants all choose polearm.
            let other = read(&f, &b, 0, class).unwrap();
            assert_eq!((other.target, other.selected, other.level), (0, Some(4), Some(1)));
            assert_eq!(other.line(), (1960, 278, 120));
            assert!(!other.matched() && other.summary().contains("技巧槽当前为长柄武器专精"));
            assert!(read(&f, &b, 4, confirmed(Some(CharacterClass::Rogue), observed)).is_none());
            tracker.observe(Scene::Unknown);
            assert!(confirmed(None, tracker.actionable()).is_none());
            assert!(read(&f, &b, 4, None).is_none());
        }
    }

    #[test]
    fn eternal_counters_change_width_without_reusing_the_previous_characters_level() {
        let mut p = image("eternal");
        let f = frame(&p);
        assert!(page(&f));
        for (row, expected) in ROWS.iter().zip([0, 7, 4, 10, 10, 10, 10]) {
            assert!(row.visible(&f), "{}", row.title);
            assert_eq!(row.level(&f), Some(expected), "{}", row.title);
        }
        let v = read(&f, &build(), 4, Some(CharacterClass::Barbarian)).unwrap();
        assert!(v.matched() && v.level == Some(10));
        // The same row was level 1 on the seasonal character. A stale badge
        // must not confirm a new 0/10 counter.
        let previous = image("side");
        let (x, y) = ROWS[0].badge;
        for v in y - 2..y + 18 {
            let start = (v * 2560 + x - 2) * 4;
            p[start..start + 112].copy_from_slice(&previous[start..start + 112]);
        }
        assert_eq!(ROWS[0].level(&frame(&p)), None);
        assert!(!ROWS[0].visible(&frame(&p)));
    }

    #[test]
    fn occlusion_never_uses_the_level_cap_or_the_hovered_orb_as_fallback() {
        let mut p = image("axe");
        let mut b = build();
        let mut crop = |x: usize, y: usize, w: usize, h: usize| {
            for v in y..y + h {
                p[(v * 2560 + x) * 4..(v * 2560 + x + w) * 4].fill(0);
            }
            read(&frame(&p), &b, 4, Some(CharacterClass::Barbarian))
        };
        let v = crop(1968, 979, 24, 18).unwrap();
        assert!(v.matched() && v.level.is_none() && v.summary().contains("等级待确认"));
        let v = crop(1750, 721, 90, 92).unwrap();
        assert!(v.selected.is_none() && !v.matched() && v.summary().contains("技巧槽待确认"));
        assert!(crop(2057, 895, 160, 30).is_none());
        let p = image("side");
        let mut f = frame(&p);
        let class = Some(CharacterClass::Barbarian);
        assert!(read(&f, &b, 8, class).is_none());
        b.variants[4].source.as_mut().unwrap().fields.insert("expertise".into(), json!([]));
        assert!(read(&f, &b, 4, class).is_none());
        b.class_catalog = Value::Null;
        assert!(read(&f, &b, 0, class).is_none());
        f.width = 2559;
        assert!(!page(&f));
        assert!(!page(&frame(&p[..p.len() - 1])));
    }

    #[test]
    #[ignore = "requires current D4_IMPORT_EXPORT and the adjacent screens in D4_EXPERTISE_WGC"]
    fn real_session_rejects_the_tree_assignment_and_paragon() {
        use std::{env, fs, path::PathBuf};
        let root = PathBuf::from(env::var_os("D4_IMPORT_EXPORT").unwrap());
        let sel: crate::desktop_session::Selection =
            serde_json::from_slice(&fs::read(root.join("25BM-5.json")).unwrap()).unwrap();
        sel.build.validate_selection(sel.variant).unwrap();
        let b = sel.build.with_class_hints();
        let class = Some(CharacterClass::Barbarian);
        let rgba = image("axe");
        let f = frame(&rgba);
        let v = read(&f, &b, sel.variant, class).unwrap();
        assert_eq!((v.target, v.selected, v.level), (4, Some(4), Some(10)));
        println!("{} {:?}", v.summary(), v.line());
        let root = PathBuf::from(env::var_os("D4_EXPERTISE_WGC").unwrap());
        for name in ["tree-side", "tree-full", "pad-paragon-34", "assign"] {
            let mut image = image::open(root.join(format!("{name}.png"))).unwrap().into_rgba8();
            for pixel in image.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            let f = frame(image.as_raw());
            assert!(!page(&f), "{name}");
            assert_ne!(
                scene::classify(&f, ClassFrame::new(f.pixels, f.width, f.height).unwrap()),
                Scene::Expertise
            );
            assert!(read(&f, &b, sel.variant, class).is_none());
        }
    }
}
