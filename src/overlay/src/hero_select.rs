//! FrontEnd_CharacterSelect (477785), CharacterDetails. This is a local
//! display identity, never a game account ID or a class vote.
use crate::{
    affix::OcrLine, character_class::CharacterClass, matcher::RectI, panel_text, paragon::Frame,
    scene::Scene,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Details {
    name: String,
    class: CharacterClass,
    realm: &'static str,
    level: Option<u32>,
    paragon: Option<u32>,
    confirmed: bool,
    visit: u64,
}

// Localized FrontEnd (477790) labels. Keep the realm key, including SSF
// and Hardcore. Incomplete or unknown realm strings never default to normal.
const REALMS: [(&str, &str); 6] = [
    ("赛季", "Seasonal"),
    ("赛季专家模式", "SeasonalHardcore"),
    ("赛季独狼", "SeasonalSoloSelfFound"),
    ("赛季专家模式独狼", "SeasonalSoloSelfFoundHardcore"),
    ("永恒", "Eternal"),
    ("永恒专家模式", "EternalHardcore"),
];

pub(crate) fn region(f: &Frame<'_>) -> Option<RectI> {
    if !crate::ui_layout::valid(f) {
        return None;
    }
    client_region((f.width, f.height))
}

pub(crate) fn client_region((width, height): (usize, usize)) -> Option<RectI> {
    // Central name, realm/campaign and class/progression stack around the
    // native details divider. Never inspect the hovered row on the left.
    let px = |v: i32| (v * height as i32 + 720) / 1440;
    let r = RectI {
        x: width as i32 / 2 - px(530),
        y: px(1010),
        w: px(1060),
        h: px(315),
    };
    (r.x >= 0 && r.x + r.w <= width as i32 && r.y + r.h <= height as i32).then_some(r)
}
fn number(text: &str, label: &str) -> Option<u32> {
    let (_, v) = text.split_once(label)?;
    let digits: String = v.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}
pub(crate) fn parse(lines: &[OcrLine], rect: RectI) -> Option<Details> {
    use CharacterClass::*;
    let mut rows: [Vec<_>; 3] = Default::default();
    for line in lines {
        let y = (line.y + line.h / 2) * 315 / rect.h;
        match y {
            0..=134 if line.x <= rect.w / 2 && line.x + line.w >= rect.w / 2 => rows[0].push(line),
            136..=209 => rows[1].push(line),
            210..=290 => rows[2].push(line),
            _ => {}
        }
    }
    for row in &mut rows {
        row.sort_by_key(|l| l.x);
    }
    let [title] = rows[0].as_slice() else {
        return None;
    };
    let name = title.text.trim();
    if name.is_empty() || !name.chars().all(char::is_alphanumeric) {
        return None;
    }
    let joined = |i: usize| {
        rows[i]
            .iter()
            .flat_map(|l| l.text.chars())
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
    };
    let realm_text = joined(1);
    let realm_label = realm_text.split(['|', '丨', '“', '"', '「']).next()?;
    let realm = REALMS.iter().find(|(label, _)| *label == realm_label)?.1;
    let info = joined(2);
    let class = [
        ("野蛮人", Barbarian),
        ("德鲁伊", Druid),
        ("死灵法师", Necromancer),
        ("游侠", Rogue),
        ("巫师", Sorcerer),
        ("灵巫", Spiritborn),
        ("圣骑士", Paladin),
        ("术士", Warlock),
    ]
    .into_iter()
    .find(|(label, _)| info.starts_with(label))?
    .1;
    let level = number(&info, "等级");
    let paragon = number(&info, "巅峰");
    Some(Details {
        name: name.to_owned(),
        class,
        realm,
        level,
        paragon,
        confirmed: false,
        visit: 0,
    })
}

// Compare bright foreground text, not the animated character behind it.
// The signature can invalidate a reading but can never supply another vote.
fn text_mask(f: &Frame<'_>, r: RectI) -> Vec<u8> {
    let mut out = Vec::with_capacity((r.w * r.h) as usize);
    for y in r.y..r.y + r.h {
        let start = (y as usize * f.width + r.x as usize) * 4;
        out.extend(
            f.pixels[start..start + r.w as usize * 4]
                .chunks_exact(4)
                .map(|p| p[1].saturating_sub(144)),
        );
    }
    out
}
#[derive(Default)]
pub(crate) struct Reader {
    ocr: panel_text::Reader,
    mask: Vec<u8>,
    first: Option<Details>,
    details: Option<Details>,
    visit: u64,
    lobby: bool,
    retry: Option<Instant>,
    left: Option<Instant>,
}
impl Reader {
    pub fn last_visible(&self) -> Option<Details> {
        self.details.clone().filter(|d| self.lobby || d.confirmed)
    }
    pub fn clear(&mut self) {
        self.ocr.clear();
        self.mask.clear();
        self.first = None;
        self.details = None;
        self.retry = None;
        self.left = None;
        self.lobby = false;
    }
    pub fn observe_capture(
        &mut self,
        engine: &Arc<panel_text::Engine>,
        input: &crate::capture::FrameInput<'_>,
        scene: Scene,
        now: Instant,
    ) {
        use crate::capture::FrameInput;
        if scene == Scene::Disconnected {
            self.clear();
            return;
        }
        if scene != Scene::CharacterSelection {
            if self.lobby {
                self.lobby = false;
                self.ocr.clear();
                self.first = None;
                self.mask.clear();
                self.left = Some(now);
            }
            if self
                .left
                .is_some_and(|at| now.duration_since(at) > Duration::from_secs(60))
            {
                self.clear();
            }
            return;
        }
        if !self.lobby {
            self.clear();
            self.visit += 1;
            self.lobby = true;
        }
        let (height, rect, mask) = match input {
            FrameInput::Client(frame) => {
                let Some(rect) = region(frame) else {
                    self.clear();
                    return;
                };
                (frame.height, rect, text_mask(frame, rect))
            }
            FrameInput::Details { height, rect, pixels } => {
                let mask = pixels.chunks_exact(4).map(|p| p[1].saturating_sub(144)).collect();
                (*height, *rect, mask)
            }
            FrameInput::Disconnected => {
                self.clear();
                return;
            }
        };
        // Compare name and lower text separately so that small name changes
        // cannot be hidden by identical class and campaign text.
        let cut = (rect.h * 135 / 315 * rect.w) as usize;
        let agrees =
            |a: &[u8], b: &[u8]| crate::ui_layout::correlation(a, b).is_some_and(|s| s >= 0.99);
        if !self.mask.is_empty()
            && (self.mask.len() != mask.len()
                || !agrees(&self.mask[..cut], &mask[..cut])
                || !agrees(&self.mask[cut..], &mask[cut..]))
        {
            self.ocr.clear();
            self.first = None;
            self.details = None;
            self.mask.clear();
            self.retry = None;
        }
        if self.details.is_some() {
            return;
        }
        if let Some(reply) = self.ocr.poll() {
            let next = reply.and_then(|lines| parse(&lines, rect));
            if next.is_some() && next == self.first {
                self.details = next.map(|d| Details {
                    visit: self.visit,
                    ..d
                });
                return;
            }
            self.first = next;
        }
        // Preserve the original client height and coordinates for OCR scaling.
        if self.retry.is_none_or(|at| now >= at)
            && self.ocr.submit_crop(engine, rect, height, || match input {
                FrameInput::Client(frame) => panel_text::copy(frame, rect),
                FrameInput::Details { pixels, .. } => pixels.to_vec(),
                FrameInput::Disconnected => unreachable!(),
            })
        {
            if self.mask.is_empty() {
                self.mask = mask;
            }
            self.retry = Some(now + Duration::from_millis(150));
        }
    }
    pub fn status(&mut self, game: Option<CharacterClass>, blocked: bool) -> Option<Details> {
        if self.lobby {
            return self.details.clone();
        }
        let d = self.details.as_mut()?;
        if blocked || game.is_some_and(|c| c != d.class) {
            self.clear();
            return None;
        }
        game?;
        self.left = None;
        d.confirmed = true;
        Some(d.clone())
    }
}
