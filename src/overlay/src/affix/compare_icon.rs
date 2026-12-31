//! Compare the equipped tooltip with the two paper-doll items on this frame.
//! Neither the hovered item's artwork nor an icon from the guide is evidence.
use super::{slot_icon::light, AffixView, CardTrack};
use crate::paragon::Frame;

#[derive(Clone, Copy, Debug)]
struct Scores {
    art: [f32; 2],
    socket: Option<[f32; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        match (art, socket) {
            (Some(a), Some(b)) if a != b => Evidence::Conflict,
            (Some(slot), _) | (_, Some(slot)) => Evidence::Slot(slot),
            _ => Evidence::Unknown,
        }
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
        let result = scores(frame, view, cache.offset, slots);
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
    let mut art = [0f32; 2];
    for zoom in [1.4, 1.5, 1.6] {
        for dy in (-16..=16).step_by(2) {
            for dx in (-8..=8).step_by(2) {
                let mut pair = [Correlation::default(), Correlation::default()];
                for y in (-40i32..=40).step_by(5) {
                    let v = icon.1 + px(dy as f32 + y as f32 * zoom);
                    for x in (-27i32..=27).step_by(3) {
                        if x * x + y * y < 18 * 18 {
                            continue;
                        }
                        let u = icon.0 + px(dx as f32 + x as f32 * zoom);
                        let a = light(frame, u, v) as f32;
                        for (s, (sx, sy)) in pair.iter_mut().zip(slots) {
                            s.sample(a, light(frame, sx + px(x as f32), sy + px(y as f32)) as f32);
                        }
                    }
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
    Some(Scores { art, socket })
}
