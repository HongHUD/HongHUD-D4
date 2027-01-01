//! The red rim, not the node artwork or the surrounding red fog, indicates
//! allocation. Glyph artwork is shared by several names in the same class.
use super::{Field, Frame, GlyphSocket, Mark, MarkKind, RIM_REACH};
#[cfg(test)]
use std::{collections::HashMap, sync::LazyLock};

#[cfg(test)]
#[derive(serde::Deserialize)]
struct Catalog {
    glyphs: HashMap<String, HashMap<String, u32>>,
}
#[cfg(test)]
static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../data/scene-paragon.json"))
        .expect("board and glyph catalog")
});

#[cfg(test)]
fn glyph_art(class: &str, name: &str) -> Option<u32> {
    CATALOG.glyphs.get(class)?.get(name).copied()
}

impl Frame<'_> {
    pub(super) fn allocated(&self, x: f32, y: f32, pitch: f32, field: Field) -> Option<bool> {
        // Sample between the horizontal/vertical links. Reject a uniform
        // wash, a red line and a clipped or partly covered ring.
        const RAYS: [(f32, f32); 4] = [
            (0.980785, 0.19509),
            (0.83147, 0.55557),
            (0.55557, 0.83147),
            (0.19509, 0.980785),
        ];
        let mut hits = 0;
        let mut all_quadrants = true;
        for (sx, sy) in [(1., 1.), (1., -1.), (-1., 1.), (-1., -1.)] {
            let before = hits;
            for (dx, dy) in RAYS {
                let (dx, dy) = (dx * sx * pitch, dy * sy * pitch);
                let sample = |r: f32| {
                    let (r, g, b) = self.rgb((x + dx * r) as usize, (y + dy * r) as usize);
                    if r >= 60. {
                        (r - g.max(b)).max(0.)
                    } else {
                        0.
                    }
                };
                if !field.covers(x + dx * RIM_REACH, y + dy * RIM_REACH, self) {
                    return None;
                }
                // After a missing quadrant we still need to distinguish a
                // complete negative from a clipped ring, without more reads.
                if !all_quadrants { continue; }
                let peak = (0..8)
                    .map(|i| sample(0.29 + 0.023 * i as f32))
                    .fold(0f32, f32::max);
                let background = (sample(0.19) + sample(RIM_REACH)) * 0.5;
                if peak >= 36. && peak - background >= 24. {
                    hits += 1;
                }
            }
            all_quadrants &= hits > before;
        }
        Some(all_quadrants && hits >= 10)
    }
}

// An unreadable rim neither confirms a prior socket observation nor authorizes
// a new title read. Compare the original, unrotated catalog cell within its board.
fn glyph_key<'a>(
    socket: Option<&'a GlyphSocket>, name: Option<&'a str>, active: Option<bool>,
) -> Option<(&'a GlyphSocket, &'a str)> {
    if active != Some(true) { return None; }
    Some((socket?, name.filter(|name| !name.trim().is_empty())?))
}

impl Mark {
    pub(super) fn glyph_key(&self) -> Option<(&GlyphSocket, &str)> {
        glyph_key(self.socket.as_ref(), self.label.as_deref(), self.active)
    }

    pub(super) fn glyph_under_pointer(&self, frame: &Frame<'_>, cursor: (f32, f32)) -> bool {
        self.kind == MarkKind::Glyph && self.active == Some(true)
            && (self.x - cursor.0).hypot(self.y - cursor.1) <= self.pitch * 0.42
            && self.filled_socket(frame)
    }

    fn filled_socket(&self, frame: &Frame<'_>) -> bool {
        // An unlocked, still-empty socket also has an allocated rim.
        let filled = (-3..=3)
            .flat_map(|dx| (-3..=3).map(move |dy| (dx, dy)))
            .filter(|&(dx, dy)| {
                let (r, g, b) = frame.rgb(
                    (self.x + self.pitch * 0.055 * dx as f32) as usize,
                    (self.y + self.pitch * 0.055 * dy as f32) as usize,
                );
                r > 88. && r - b > 40. && g > 36.
            })
            .count();
        filled >= 8
    }
}

// Hold an exact OCR result only while the same socket, icon and scale
// remain visible. Clicking, changing context or losing the board clears it.
pub(super) struct GlyphStamp {
    pub(super) socket: GlyphSocket,
    name: String,
    position: (f32, f32, f32),
    pixels: [u8; 49],
}
impl GlyphStamp {
    fn sample(mark: &Mark, frame: &Frame<'_>) -> [u8; 49] {
        std::array::from_fn(|i| {
            let x = mark.x + (i % 7) as f32 * mark.pitch * 0.064 - mark.pitch * 0.192;
            let y = mark.y + (i / 7) as f32 * mark.pitch * 0.064 - mark.pitch * 0.192;
            frame.neutral(x as usize, y as usize)
        })
    }
    pub(super) fn new(socket: &GlyphSocket, name: &str, mark: &Mark, frame: &Frame<'_>) -> Self {
        Self {
            socket: socket.clone(),
            name: name.to_owned(),
            position: (mark.x, mark.y, mark.pitch),
            pixels: Self::sample(mark, frame),
        }
    }
    pub(super) fn matches(&self, mark: &Mark, frame: &Frame<'_>) -> bool {
        mark.glyph_key() == Some((&self.socket, self.name.as_str()))
            && (self.position.0 - mark.x).hypot(self.position.1 - mark.y) < 1.
            && (self.position.2 - mark.pitch).abs() < 0.25
            && mark.filled_socket(frame)
            && self
                .pixels
                .iter()
                .zip(Self::sample(mark, frame))
                .filter(|(a, b)| a.abs_diff(*b) > 16)
                .count()
                <= 4
    }
}

pub(super) fn glyph_matches(header: &str, name: &str) -> bool {
    // Never accept a substring in the description or the name of another glyph.
    let Some(first) = header.lines().map(str::trim).find(|s| !s.is_empty()) else {
        return false;
    };
    let title = first.split_whitespace().collect::<String>();
    let title = title
        .strip_prefix("雕文：")
        .or_else(|| title.strip_prefix("雕文:"))
        .unwrap_or(&title);
    !name.is_empty() && title == name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matcher::RectI;

    #[test]
    fn glyph_title_belongs_only_to_the_observed_socket() {
        let selection: crate::desktop_session::Selection = serde_json::from_str(
            include_str!("../../../../test/fixtures/paragon/25bm-v5.json")).unwrap();
        let boards = &selection.build.variants[selection.variant].paragon;
        let socket = |b: &crate::build_data::ParagonBoard| GlyphSocket {
            board: b.id.clone(), cell: b.glyphs[0].cell,
        };
        let first = socket(&boards[0]);
        let last = socket(boards.last().unwrap());
        assert_eq!(first.cell, last.cell);
        let title = boards[0].glyphs[0].name.as_str();
        let confirmed = Some((&first, title));
        assert_eq!(glyph_key(Some(&first), Some(title), Some(true)), confirmed);
        assert_ne!(glyph_key(Some(&last), Some(title), Some(true)), confirmed);
        let other_name = boards[1].glyphs[0].name.as_str();
        assert_ne!(glyph_key(Some(&first), Some(other_name), Some(true)), confirmed);
        for active in [Some(false), None] {
            assert_eq!(glyph_key(Some(&first), Some(title), active), None);
        }
        assert_eq!(glyph_key(None, Some(title), Some(true)), None);
        assert_eq!(glyph_key(Some(&first), Some(" "), Some(true)), None);
    }

    #[test]
    fn real_rims_distinguish_active_common_magic_and_rare_nodes_from_neighbours() {
        for (name, pitch, yes, no) in [
            (
                "eternal-zoom.png",
                28.,
                [(2220., 492.), (2220., 548.), (2305., 378.)],
                [(2248., 378.), (2220., 435.)],
            ),
            (
                "root.jpg",
                36.,
                [(1386., 856.), (1386., 1002.), (1386., 967.)],
                [(1421., 713.), (1242., 930.)],
            ),
        ] {
            let mut image = image::open(format!("../../test/fixtures/paragon/{name}"))
                .unwrap()
                .to_rgba8();
            for pix in image.pixels_mut() {
                pix.0.swap(0, 2);
            }
            let frame = Frame {
                pixels: image.as_raw(),
                width: image.width() as usize,
                height: image.height() as usize,
            };
            let field = Field {
                clip: RectI {
                    x: 0,
                    y: 0,
                    w: image.width() as i32,
                    h: image.height() as i32,
                },
                full: false,
            };
            for (expected, points) in [(true, &yes[..]), (false, &no[..])] {
                for &(x, y) in points {
                    assert_eq!(
                        frame.allocated(x, y, pitch, field),
                        Some(expected),
                        "{name} {x} {y}"
                    );
                }
            }
        }
    }
    #[test]
    fn red_fog_and_board_seams_are_not_activation() {
        let field = Field {
            clip: RectI {
                x: 0,
                y: 0,
                w: 64,
                h: 64,
            },
            full: false,
        };
        for half in [2, 32] {
            let mut pixels = vec![0; 64 * 64 * 4];
            for (i, pix) in pixels.chunks_exact_mut(4).enumerate() {
                if (i % 64).abs_diff(32) <= half || (i / 64).abs_diff(32) <= half {
                    pix[2] = 244;
                }
            }
            let frame = Frame {
                pixels: &pixels,
                width: 64,
                height: 64,
            };
            assert_eq!(frame.allocated(32., 32., 40., field), Some(false));
        }
    }
    #[test]
    fn a_shared_glyph_icon_never_proves_its_name() {
        let id = glyph_art("Barbarian", "利用").unwrap();
        assert_eq!(glyph_art("Barbarian", "领地"), Some(id));
        assert!(crate::scene_symbols::bytes(&format!("glyph-{id}")).is_some());
        assert!(glyph_matches(
            " 雕文：利 用 \n等级 15",
            "利用"
        ));
        assert!(!glyph_matches(
            "领地
利用",
            "利用"
        ));
        assert!(!glyph_matches("利用者", "利用"));
        assert!(!glyph_matches("雕文插槽", "利用"));
    }
}
