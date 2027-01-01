//! Compare the equipped tooltip with the two paper-doll items on this frame.
//! Neither the hovered item's artwork nor an icon from the guide is evidence.
use super::{slot_icon::light, AffixView, CardTrack};
use crate::paragon::Frame;

#[derive(Clone, Copy, Debug)]
struct Scores {
    art: [f32; 2],
    socket: Option<[f32; 2]>,
    tint: Option<[f32; 2]>,
    gem_tint: Option<[f32; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Evidence {
    Unknown,
    Slot(bool),
    Conflict,
}

impl Scores {
    fn evidence(self) -> Evidence {
        // Close matches (same art on both fingers, or two identical gems)
        // are inconclusive. Never break ties by order or by guide contents.
        let winner = |[a, b]: [f32; 2], floor, gap| {
            (a.max(b) >= floor && (a - b).abs() >= gap).then_some(b > a)
        };
        let art = winner(self.art, 0.55, 0.15);
        let socket = self.socket.and_then(|s| winner(s, 0.56, 0.18));
        // The same socketed gem may be present on both hands in a shaded
        // stash. Use a distinct matching background only with a confirmed
        // shape on that side. Colour alone never authorizes a target.
        let tint = self
            .tint
            .and_then(|v| winner(v, 0.95, 0.50))
            .filter(|&slot| {
                let i = usize::from(slot);
                self.art[i] >= 0.55 || self.socket.is_some_and(|s| s[i] >= 0.56)
            });
        // Two gems can have almost the same silhouette. Use the colour of
        // the insert itself only when the socket shape supports that slot.
        let gem = self.gem_tint.and_then(|v| winner(v, 0.95, 0.50)).filter(|&slot| {
            self.socket.is_some_and(|s| s[usize::from(slot)] >= 0.56)
        });
        let mut found = Evidence::Unknown;
        for side in [art, socket, tint, gem].into_iter().flatten() {
            if matches!(found, Evidence::Slot(old) if old != side) {
                return Evidence::Conflict;
            }
            found = Evidence::Slot(side);
        }
        found
    }
}

// The OCR generation protects text, not the tooltip artwork or the two
// equipped icons behind it. Either can change without moving the lettering.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    generation: u64,
    offset: Point,
    slots: [Point; 2],
    size: (usize, usize),
    alternate: Option<bool>,
}

#[derive(Default)]
pub(super) struct Comparison {
    paired_focus: Option<u64>,
    cached: Option<(Key, Evidence)>,
    inputs: InputStamp,
}

// One comparison only. Keep the original bytes in one allocation and check
// them by row on a fresh capture. A poll of that capture needs no pixel work.
#[derive(Default)]
struct InputStamp {
    rows: Vec<std::ops::Range<usize>>,
    bytes: Vec<u8>,
}

impl InputStamp {
    fn remember(&mut self, source: &[u8], row: std::ops::Range<usize>) {
        self.bytes.extend_from_slice(&source[row.clone()]);
        self.rows.push(row);
    }

    fn matches(&self, source: &[u8]) -> bool {
        let mut bytes = self.bytes.as_slice();
        !self.rows.is_empty() && self.rows.iter().all(|row| {
            let (expected, rest) = bytes.split_at(row.len());
            bytes = rest;
            source.get(row.clone()) == Some(expected)
        })
    }
}

#[test]
fn comparison_cache_requires_all_recorded_byte_ranges() {
    // Pure slice equality, without a capture, clock or inferred image labels.
    let mut stamp = InputStamp::default();
    let input = b"one:ignored:two";
    assert!(!stamp.matches(input));
    stamp.remember(input, 0..3);
    stamp.remember(input, 12..15);
    assert!(stamp.matches(input));
    assert!(stamp.matches(b"one:changed:two"));
    assert!(!stamp.matches(b"ONE:ignored:two"));
    assert!(!stamp.matches(b"one:ignored:TWO"));
    assert!(!stamp.matches(b"one:ignored:tw"));
}

impl Comparison {
    // The equipped track can be cleared while its partner is still live.
    // Remember that this focus needs evidence, never which side won.
    pub(super) fn mark_pair(&mut self, focus: u64) {
        self.paired_focus = Some(focus);
    }

    pub(super) fn missing(&self, focus: u64, opening: bool) -> Option<Evidence> {
        (opening || self.paired_focus == Some(focus)).then_some(Evidence::Unknown)
    }

    pub(super) fn observe(&mut self, pixels: &[u8], size: (usize, usize)) {
        if self.cached.is_some_and(|(key, _)| key.size != size || !self.inputs.matches(pixels)) {
            self.cached = None;
        }
    }

    pub(super) fn inspect(
        &mut self,
        frame: &Frame<'_>,
        track: &CardTrack,
        slots: [Point; 2],
        alternate: Option<bool>,
    ) -> Evidence {
        let (Some(cache), Some(view)) = (&track.cached, track.views.first()) else {
            self.cached = None;
            return Evidence::Unknown;
        };
        let key = Key {
            generation: track.generation,
            offset: cache.offset,
            size: (frame.width, frame.height),
            slots,
            alternate,
        };
        if let Some((_, evidence)) = self.cached.filter(|(k, _)| *k == key) {
            return evidence;
        }
        #[cfg(test)]
        let start = std::time::Instant::now();
        self.inputs.bytes.clear();
        self.inputs.rows.clear();
        let result = scores(frame, view, cache.offset, slots, &mut self.inputs);
        #[cfg(test)]
        if std::env::var_os("D4_CARD_PROBE").is_some() {
            eprintln!("art {result:?} {} us", start.elapsed().as_micros());
        }
        let evidence = result.map_or(Evidence::Unknown, Scores::evidence);
        self.cached = result.map(|_| (key, evidence));
        evidence
    }
}

#[derive(Default)]
struct Correlation {
    n: f32,
    a: f32,
    b: f32,
    aa: f32,
    bb: f32,
    ab: f32,
}

impl Correlation {
    fn sample(&mut self, a: f32, b: f32) {
        self.n += 1.;
        self.a += a;
        self.b += b;
        self.aa += a * a;
        self.bb += b * b;
        self.ab += a * b;
    }

    fn score(&self) -> f32 {
        let va = self.n * self.aa - self.a * self.a;
        let vb = self.n * self.bb - self.b * self.b;
        if va.min(vb) < (self.n * 10.).powi(2) {
            return 0.;
        }
        (self.n * self.ab - self.a * self.b) / (va * vb).sqrt()
    }
}

type Point = (i32, i32);

// A scale and shift determine each axis independently. Round once per
// coordinate, preserving the native sample grid and correlation order.
fn offsets<const POINTS: usize, const SHIFTS: usize>(
    scale: f32, step: i32, sample: impl Fn(i32) -> f32,
) -> [[i32; POINTS]; SHIFTS] {
    let grid: [f32; POINTS] = std::array::from_fn(|i| sample(i as i32 - (POINTS / 2) as i32));
    std::array::from_fn(|i| {
        let shift = ((i as i32 - (SHIFTS / 2) as i32) * step) as f32;
        grid.map(|point| ((shift + point) * scale).round() as i32)
    })
}

fn scores(
    frame: &Frame<'_>, view: &AffixView, offset: Point, slots: [Point; 2], stamp: &mut InputStamp,
) -> Option<Scores> {
    if frame.pixels.len() < frame.width * frame.height * 4 {
        return None;
    }
    let scale = frame.height as f32 / 1200.;
    let px = |v: f32| (v * scale).round() as i32;
    let mut remember = |(x, y): Point, w: i32, h: i32| {
        if x < w || y < h || x + w >= frame.width as i32 || y + h >= frame.height as i32 {
            return false;
        }
        for row in y - h..=y + h {
            let start = (row as usize * frame.width + (x - w) as usize) * 4;
            stamp.remember(frame.pixels, start..start + (2 * w + 1) as usize * 4);
        }
        true
    };
    // ItemTooltipTemplate MainStack (450), inset and title column, right
    // aligned ItemIcon (115 x 157). Anchor on the first printed title row.
    // A pale equipped banner can change the measured top of the outer rail.
    let icon = (
        view.header.x + px(450. - 36. - 11. - 8. - 115. / 2.),
        view.title_rect.y + offset.1 + px(157. / 2. - 30.),
    );
    if !remember(icon, px(60.), px(86.))
        || !slots.into_iter().all(|p| remember(p, px(30.), px(44.)))
    {
        return None;
    }
    // Ignore the socket badge covering the central part of the inventory
    // icon. Compare on the two native grids without resizing either image.
    // The inventory pixels do not depend on template scale or alignment.
    // Read them once instead of revisiting both slots on every search step.
    let mut samples = Vec::with_capacity(17 * 19);
    for (j, y) in (-40i32..=40).step_by(5).enumerate() {
        for (i, x) in (-27i32..=27).step_by(3).enumerate() {
            if x * x + y * y < 18 * 18 {
                continue;
            }
            let actual =
                slots.map(|(sx, sy)| light(frame, sx + px(x as f32), sy + px(y as f32)) as f32);
            samples.push((i, j, actual));
        }
    }
    let mut art = [0f32; 2];
    for zoom in [1.4, 1.5, 1.6] {
        let xs = offsets::<19, 9>(scale, 2, |i| (i * 3) as f32 * zoom);
        let ys = offsets::<17, 17>(scale, 2, |i| (i * 5) as f32 * zoom);
        for dy in &ys {
            for dx in &xs {
                let mut pair = [Correlation::default(), Correlation::default()];
                for &(x, y, actual) in &samples {
                    let a = light(frame, icon.0 + dx[x], icon.1 + dy[y]) as f32;
                    pair[0].sample(a, actual[0]);
                    pair[1].sample(a, actual[1]);
                }
                for i in 0..2 {
                    art[i] = art[i].max(pair[i].score());
                }
            }
        }
    }
    let mut gem_tint = None;
    let socket = view.sockets.single_socket().and_then(|r| {
        let gem = (r.x + r.w / 2 + offset.0, r.y + r.h / 2 + offset.1);
        if !remember(gem, r.w / 2, r.h / 2) {
            return None;
        }
        let mut reference = Vec::with_capacity(19 * 19);
        for (j, y) in (-9i32..=9).enumerate() {
            for (i, x) in (-9i32..=9).enumerate() {
                if x * x + y * y <= 81 {
                    let a = light(frame, gem.0 + x * r.w / 20, gem.1 + y * r.h / 20) as f32;
                    reference.push((i, j, a));
                }
            }
        }
        let mut best = [0f32; 2];
        for zoom in [1.125, 1.25, 1.375] {
            let positions = offsets::<19, 5>(scale, 1, |i| i as f32 * zoom * 4. / 3.);
            for dy in &positions {
                for dx in &positions {
                    let mut pair = [Correlation::default(), Correlation::default()];
                    for &(x, y, a) in &reference {
                        for (s, (sx, sy)) in pair.iter_mut().zip(slots) {
                            s.sample(a, light(frame, sx + dx[x], sy + dy[y]) as f32);
                        }
                    }
                    for i in 0..2 {
                        best[i] = best[i].max(pair[i].score());
                    }
                }
            }
        }
        // The inner part of the measured socket and both paper-doll badges
        // are already in the input stamp. Ignore their rims and item art.
        if best.iter().any(|&v| v >= 0.56) {
            gem_tint = compare_tint(frame, gem, slots, scale, Some(r.w.min(r.h) / 3));
        }
        Some(best)
    });
    let header = (view.header.x + px(112.), view.title_rect.y + offset.1 + px(40.));
    let tint = remember(header, px(104.), px(40.))
        .then(|| compare_tint(frame, header, slots, scale, None))
        .flatten();
    Some(Scores { art, socket, tint, gem_tint })
}

// Compare like regions: item backgrounds or the centres of socketed gems.
// Chroma direction is invariant to a neutral shade over the character panel.
fn compare_tint(
    frame: &Frame<'_>,
    reference: Point,
    slots: [Point; 2],
    scale: f32,
    gem_radius: Option<i32>,
) -> Option<[f32; 2]> {
    let px = |n: i32| (scale * n as f32).round() as i32;
    let hue = |(cx, cy): Point, slot: bool| {
        let (mut x, mut y, mut n) = (0f32, 0f32, 0f32);
        let mut area = 0;
        let (half, height, step) = if gem_radius.is_some() {
            (6, 6, 1)
        } else {
            (if slot { 26 } else { 104 }, 40, 4)
        };
        for dy in (-height..=height).step_by(step) {
            for dx in (-half..=half).step_by(step) {
                let (u, v) = if let Some(radius) = gem_radius {
                    if radius < 1 || dx * dx + dy * dy > half * half { continue; }
                    let radius = if slot { px(18) * 2 / 3 } else { radius };
                    (cx + dx * radius / half, cy + dy * radius / height)
                } else {
                    if slot && dx * dx + dy * dy < 18 * 18 { continue; }
                    (cx + px(dx), cy + px(dy))
                };
                if !(0..frame.width as i32).contains(&u) || !(0..frame.height as i32).contains(&v) {
                    return None;
                }
                let pos = (v as usize * frame.width + u as usize) * 4;
                let [b, g, r] = [
                    frame.pixels[pos] as f32,
                    frame.pixels[pos + 1] as f32,
                    frame.pixels[pos + 2] as f32,
                ];
                area += 1;
                let hi = b.max(g).max(r);
                let lo = b.min(g).min(r);
                if hi < 16. || (hi - lo) < hi * 0.30 {
                    continue;
                }
                let (a, c) = (2. * r - g - b, 3f32.sqrt() * (g - b));
                let len = (a * a + c * c).sqrt();
                x += a / len;
                y += c / len;
                n += 1.;
            }
        }
        let norm = (x * x + y * y).sqrt();
        (n > 0. && n * 3. >= area as f32 && norm >= 0.65 * n).then(|| (x / norm, y / norm))
    };
    let (a, b) = hue(reference, false)?;
    let score = |point| hue(point, true).map(|(x, y)| a * x + b * y);
    Some([score(slots[0])?, score(slots[1])?])
}

#[test]
fn precomputed_coordinates_preserve_the_native_sampling_grid() {
    // Arithmetic only. No test images are resized or generated.
    for height in [1080, 1152, 1351, 1440, 1600, 2160] {
        let scale = height as f32 / 1200.;
        let px = |n: f32| (scale * n).round() as i32;
        for zoom in [1.4, 1.5, 1.6] {
            let xs = offsets::<19, 9>(scale, 2, |i| (i * 3) as f32 * zoom);
            let ys = offsets::<17, 17>(scale, 2, |i| (i * 5) as f32 * zoom);
            for (row, dx) in xs.iter().zip((-8..=8).step_by(2)) {
                for (&actual, x) in row.iter().zip((-27..=27).step_by(3)) {
                    assert_eq!(actual, px(dx as f32 + x as f32 * zoom));
                }
            }
            for (row, dy) in ys.iter().zip((-16..=16).step_by(2)) {
                for (&actual, y) in row.iter().zip((-40..=40).step_by(5)) {
                    assert_eq!(actual, px(dy as f32 + y as f32 * zoom));
                }
            }
        }
        for zoom in [1.125, 1.25, 1.375] {
            let positions = offsets::<19, 5>(scale, 1, |i| i as f32 * zoom * 4. / 3.);
            for (row, delta) in positions.iter().zip(-2..=2) {
                for (&actual, n) in row.iter().zip(-9..=9) {
                    assert_eq!(actual, px(delta as f32 + n as f32 * zoom * 4. / 3.));
                }
            }
        }
    }
}

#[test]
fn indistinguishable_or_conflicting_evidence_cannot_select_a_slot() {
    let mut scores = Scores {
        art: [0.; 2],
        socket: None,
        tint: Some([1., 0.]),
        gem_tint: Some([0., 1.]),
    };
    assert_eq!(scores.evidence(), Evidence::Unknown);
    scores.tint = None;
    scores.socket = Some([1.; 2]);
    assert_eq!(scores.evidence(), Evidence::Slot(true));
    scores.gem_tint = Some([1.; 2]);
    assert_eq!(scores.evidence(), Evidence::Unknown);
    scores.art = [0., 1.];
    assert_eq!(scores.evidence(), Evidence::Slot(true));
    scores.socket = Some([1., 0.]);
    assert_eq!(scores.evidence(), Evidence::Conflict);
}
