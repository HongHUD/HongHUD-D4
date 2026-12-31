//! Compare the equipped tooltip with the two paper-doll items on this frame.
//! Neither the hovered item's artwork nor an icon from the guide is evidence.
use super::{slot_icon::light, AffixView, CardTrack};
use crate::paragon::Frame;

#[derive(Clone, Copy, Debug)]
struct Scores {
    art: [f32; 2],
    socket: Option<[f32; 2]>,
    tint: Option<[f32; 2]>,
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
        let mut found = Evidence::Unknown;
        for side in [art, socket, tint].into_iter().flatten() {
            if matches!(found, Evidence::Slot(old) if old != side) {
                return Evidence::Conflict;
            }
            found = Evidence::Slot(side);
        }
        found
    }
}

// The OCR stamp also covers measured socket regions. Reuse only while
// tracking that same equipped item, on the same surface, at the same offset.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    generation: u64,
    offset: Point,
    slots: [Point; 2],
    size: (usize, usize),
    alternate: Option<bool>,
}

#[derive(Default)]
pub(super) struct Comparison(Option<(Key, Evidence)>);

impl Comparison {
    pub(super) fn inspect(
        &mut self,
        frame: &Frame<'_>,
        track: &CardTrack,
        slots: [Point; 2],
        alternate: Option<bool>,
    ) -> Evidence {
        let (Some(cache), Some(view)) = (&track.cached, track.views.first()) else {
            self.0 = None;
            return Evidence::Unknown;
        };
        let key = Key {
            generation: track.generation,
            offset: cache.offset,
            size: (frame.width, frame.height),
            slots,
            alternate,
        };
        if let Some((_, evidence)) = self.0.filter(|(k, _)| *k == key) {
            return evidence;
        }
        #[cfg(test)]
        let start = std::time::Instant::now();
        let result = scores(frame, view, cache.offset, slots);
        #[cfg(test)]
        if std::env::var_os("D4_CARD_PROBE").is_some() {
            eprintln!("art {result:?} {} us", start.elapsed().as_micros());
        }
        let evidence = result.map_or(Evidence::Unknown, Scores::evidence);
        self.0 = Some((key, evidence));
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

fn scores(frame: &Frame<'_>, view: &AffixView, offset: Point, slots: [Point; 2]) -> Option<Scores> {
    let scale = frame.height as f32 / 1200.;
    let px = |v: f32| (v * scale).round() as i32;
    let inside = |(x, y): Point, w, h| {
        x >= w && y >= h && x + w < frame.width as i32 && y + h < frame.height as i32
    };
    // ItemTooltipTemplate MainStack (450), inset and title column, right
    // aligned ItemIcon (115 x 157). Anchor on the first printed title row.
    // A pale equipped banner can change the measured top of the outer rail.
    let icon = (
        view.header.x + px(450. - 36. - 11. - 8. - 115. / 2.),
        view.title_rect.y + offset.1 + px(157. / 2. - 30.),
    );
    if !inside(icon, px(60.), px(86.))
        || !slots.into_iter().all(|p| inside(p, px(30.), px(44.)))
        || frame.pixels.len() < frame.width * frame.height * 4
    {
        return None;
    }
    // Ignore the socket badge covering the central part of the inventory
    // icon. Compare on the two native grids without resizing either image.
    // The inventory pixels do not depend on template scale or alignment.
    // Read them once instead of revisiting both slots on every search step.
    let mut samples = Vec::with_capacity(17 * 19);
    for y in (-40i32..=40).step_by(5) {
        for x in (-27i32..=27).step_by(3) {
            if x * x + y * y < 18 * 18 {
                continue;
            }
            let actual =
                slots.map(|(sx, sy)| light(frame, sx + px(x as f32), sy + px(y as f32)) as f32);
            samples.push((x as f32, y as f32, actual));
        }
    }
    let mut art = [0f32; 2];
    for zoom in [1.4, 1.5, 1.6] {
        for dy in (-16..=16).step_by(2) {
            for dx in (-8..=8).step_by(2) {
                let mut pair = [Correlation::default(), Correlation::default()];
                for &(x, y, actual) in &samples {
                    let u = icon.0 + px(dx as f32 + x * zoom);
                    let v = icon.1 + px(dy as f32 + y * zoom);
                    let a = light(frame, u, v) as f32;
                    pair[0].sample(a, actual[0]);
                    pair[1].sample(a, actual[1]);
                }
                for i in 0..2 {
                    art[i] = art[i].max(pair[i].score());
                }
            }
        }
    }
    let socket = view.sockets.single_socket().and_then(|r| {
        let gem = (r.x + r.w / 2 + offset.0, r.y + r.h / 2 + offset.1);
        if !inside(gem, r.w / 2, r.h / 2) {
            return None;
        }
        let mut best = [0f32; 2];
        for zoom in [1.125, 1.25, 1.375] {
            for dy in -2..=2 {
                for dx in -2..=2 {
                    let mut pair = [Correlation::default(), Correlation::default()];
                    for y in -9i32..=9 {
                        for x in -9i32..=9 {
                            if x * x + y * y > 81 {
                                continue;
                            }
                            let a = light(frame, gem.0 + x * r.w / 20, gem.1 + y * r.h / 20) as f32;
                            for (s, (sx, sy)) in pair.iter_mut().zip(slots) {
                                s.sample(
                                    a,
                                    light(
                                        frame,
                                        sx + px(dx as f32 + x as f32 * zoom * 4. / 3.),
                                        sy + px(dy as f32 + y as f32 * zoom * 4. / 3.),
                                    ) as f32,
                                );
                            }
                        }
                    }
                    for i in 0..2 {
                        best[i] = best[i].max(pair[i].score());
                    }
                }
            }
        }
        Some(best)
    });
    let tint = compare_tint(frame, view, offset, slots, scale);
    Some(Scores { art, socket, tint })
}

// Compare the hue of the equipped header and the two item backgrounds.
// Chroma direction is invariant to a neutral shade over the character panel.
// Exclude the central socket, neutral text, the bezel and marginal badges.
fn compare_tint(
    frame: &Frame<'_>,
    view: &AffixView,
    offset: Point,
    slots: [Point; 2],
    scale: f32,
) -> Option<[f32; 2]> {
    let px = |n: i32| (scale * n as f32).round() as i32;
    let hue = |(cx, cy): Point, half: i32, socket: bool| {
        let (mut x, mut y, mut n) = (0f32, 0f32, 0f32);
        let mut area = 0;
        for dy in (-40i32..=40).step_by(4) {
            for dx in (-half..=half).step_by(4) {
                if socket && dx * dx + dy * dy < 18 * 18 {
                    continue;
                }
                let (u, v) = (cx + px(dx), cy + px(dy));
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
        (n * 3. >= area as f32 && norm >= 0.65 * n).then_some((x / norm, y / norm))
    };
    let header = (
        view.header.x + px(112),
        view.title_rect.y + offset.1 + px(40),
    );
    let (a, b) = hue(header, 104, false)?;
    let score = |point| hue(point, 26, true).map(|(x, y)| a * x + b * y);
    Some([score(slots[0])?, score(slots[1])?])
}

#[test]
fn indistinguishable_or_conflicting_evidence_cannot_select_a_slot() {
    let mut scores = Scores {
        art: [0.; 2],
        socket: None,
        tint: Some([1., 0.]),
    };
    assert_eq!(scores.evidence(), Evidence::Unknown);
    scores.tint = None;
    scores.socket = Some([1.; 2]);
    assert_eq!(scores.evidence(), Evidence::Unknown);
    scores.art = [0., 1.];
    assert_eq!(scores.evidence(), Evidence::Slot(true));
    scores.socket = Some([1., 0.]);
    assert_eq!(scores.evidence(), Evidence::Conflict);
}
