//! Validate OCR evidence against the current pixels, allowing measured translation.
use super::{tooltip_end, translated, Line, RectI, ScanJob};

#[derive(Clone)]
pub(super) struct ContentStamp(pub(super) Vec<[u8; 16]>, Option<Box<[u8]>>);

#[cfg_attr(test, derive(Clone))]
pub(super) struct TextStamp {
    pub(super) source: RectI,
    pub(super) regions: Vec<(RectI, ContentStamp)>,
}

impl TextStamp {
    pub(super) fn include_region(&mut self, job: &ScanJob, region: RectI) {
        if self.regions.iter().any(|(r, _)| *r == region) { return; }
        let local = translated(region, (-job.crop.x, -job.crop.y));
        let stamp = content_stamp(&job.pixels, job.crop.w as usize, job.crop.h as usize, local, job.height);
        if !stamp.0.is_empty() {
            self.regions.push((region, stamp));
        }
    }

    pub(super) fn new(job: &ScanJob, header: RectI, lines: &[Line], change_bottom: i32) -> Self {
        let scale = |n: f32| (n * job.height as f32 / 1152.0).round() as i32;
        // A stable header alone cannot validate a previous item's loss list.
        let bottom = tooltip_end(lines, header, job.height).unwrap_or(header.y + scale(430.0))
            .max(change_bottom);
        // Mythic particles move behind both the name and rarity text. Verify
        // these cards from the item power down through the affix rows.
        let mythic = lines.iter().any(|line| {
            line.rect.y == header.y && line.text.contains("神话")
        });
        let anchor = if mythic {
            lines.iter().find(|line| {
                line.rect.y > header.y
                    && line.rect.y + line.rect.h == header.y + header.h
                    && line.rect.x == header.x
            }).map_or(header, |power| power.rect)
        } else {
            header
        };
        // Use the same two-row band as the title reader. A one-character
        // continuation of the slot name also participates in the card stamp.
        let kind = lines.iter().find(|l| l.rect.y == header.y);
        let horadric = kind.is_some_and(|l| l.text.contains("赫拉迪姆") && l.text.contains("传奇"));
        let ending = kind.and_then(|l| l.text.trim().chars().next_back());
        let mut regions = Vec::new();
        for line in lines {
            let rect = line.rect;
            // A wrapped mythic effect can end in a single letter plus
            // punctuation. It is required evidence, unlike a stray bullet.
            let short_tail = (rect.y < header.y && ending.is_some_and(|c| {
                c.is_alphabetic() && line.text.trim().strip_prefix(c) == Some("")
            })) || (mythic && rect.y >= header.y + header.h
                && line.text.trim_end().ends_with('。') && line.text.chars().any(char::is_alphabetic));
            if rect.y < header.y - scale(88.0)
                || rect.y > bottom
                || rect.x < header.x - scale(9.0)
                || rect.x > header.x + scale(80.0)
                || (!short_tail && line.text.chars().filter(|c| c.is_alphanumeric()).take(2).count() < 2)
                || (mythic && rect.y < anchor.y)
            {
                continue;
            }
            let x = (rect.x - scale(3.0)).max(job.crop.x + 4);
            let y = (rect.y - scale(3.0)).max(job.crop.y + 4);
            let right_limit = job.crop.x + job.crop.w - 4;
            let right = (rect.x + rect.w + scale(4.0)).min(right_limit);
            let bottom = (rect.y + rect.h + scale(3.0)).min(job.crop.y + job.crop.h - 4);
            if right > x && bottom > y {
                regions.push(RectI { x, y, w: right - x, h: bottom - y });
            }
        }
        // The type and item-power lines are the best anchors when a card moves.
        regions.sort_by_key(|region| (region.y - header.y).abs());
        let regions: Vec<_> = regions.into_iter().chain(std::iter::once(anchor))
            .map(|region| {
                let local = translated(region, (-job.crop.x, -job.crop.y));
                let size = (job.crop.w as usize, job.crop.h as usize);
                let mut stamp = content_stamp(&job.pixels, size.0, size.1, local, job.height);
                if horadric && region.y + region.h <= header.y {
                    stamp.1 = horadric_title(&job.pixels, size, local);
                }
                (region, stamp)
            })
            .filter(|(_, stamp)| !stamp.0.is_empty())
            .collect();
        Self { source: job.crop, regions }
    }

    pub(super) fn matches(&self, frame: &[u8], (width, height): (usize, usize), offset: (i32, i32)) -> bool {
        !self.regions.is_empty() && self.regions.iter().all(|&(region, ref stamp)| {
            let region = translated(region, offset);
            if let Some(ink) = &stamp.1 {
                title_pixels(frame, (width, height), region).is_some_and(|pixels| {
                    pixels.zip(ink.iter()).all(|(px, &old)| title_ink(px).abs_diff(old) <= 64)
                })
            } else {
                stamp.matches(text_blocks(frame, width, height, region, height))
            }
        })
    }

    pub(super) fn covers(&self, row: RectI) -> bool {
        self.region_for(row).is_some()
    }

    fn region_for(&self, row: RectI) -> Option<&(RectI, ContentStamp)> {
        let (x, y) = (row.x + row.w / 2, row.y + row.h / 2);
        self.regions.iter().find(|(r, _)| {
            x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
        })
    }

    // A comparison changes the body deltas, so the complete OCR stamp must
    // still expire. These three rows may retain F8 intent, never OCR output.
    pub(super) fn focus_header(&self, rows: [RectI; 3]) -> Option<Self> {
        let regions = rows.into_iter().map(|row| self.region_for(row).cloned())
            .collect::<Option<Vec<_>>>()?;
        Some(Self { source: self.source, regions })
    }

    pub(super) fn inside(&self, bounds: RectI, offset: (i32, i32)) -> bool {
        self.regions.first().is_some_and(|(header, _)| {
            let line = translated(*header, offset);
            line.x >= bounds.x - 8 && line.x <= bounds.x + bounds.w / 4
                && line.y >= bounds.y - 16 && line.y + line.h <= bounds.y + bounds.h + 16
        })
    }

    pub(super) fn align(
        &self,
        frame: &[u8],
        size: (usize, usize),
        bounds: RectI,
        known: (i32, i32),
    ) -> Option<(i32, i32)> {
        if self.inside(bounds, known) && self.matches(frame, size, known) {
            return Some(known);
        }
        let expected = (bounds.x - self.source.x, bounds.y - self.source.y);
        if (expected.0 - known.0).abs().max((expected.1 - known.1).abs()) < 3 {
            for y in known.1 - 2..=known.1 + 2 {
                for x in known.0 - 2..=known.0 + 2 {
                    if (x, y) != known && self.matches(frame, size, (x, y)) {
                        return Some((x, y));
                    }
                }
            }
            return None;
        }
        // Locator coordinates are quantized by the downsampling grid and the
        // detectable part of the border can vary with the scene behind it.
        let x_slack = (size.1 as i32 / 115).max(3);
        let y_slack = (size.1 as i32 / 48).max(4);
        (0..=y_slack).flat_map(|y| [expected.1 + y, expected.1 - y]).find_map(|y| {
            (0..=x_slack).flat_map(|x| [expected.0 + x, expected.0 - x])
                .find_map(|x| self.matches(frame, size, (x, y)).then_some((x, y)))
        })
    }
}

// The moving teal glow behind Horadric names changes luminance even
// along glyph edges. Only for these orange-on-teal titles, compare
// every pixel's red ink after suppressing the teal light. A sparser
// luminance check can miss a single stroke or reject an unchanged name.
// Never apply this to rarity, power, affixes, socket icons or other gear.
fn title_ink(bgra: &[u8]) -> u8 {
    bgra[2].saturating_sub(bgra[0] / 2)
}

fn title_pixels(
    frame: &[u8], (width, height): (usize, usize), rect: RectI,
) -> Option<impl Iterator<Item = &[u8]>> {
    if rect.x < 0 || rect.y < 0 || rect.x + rect.w > width as i32 || rect.y + rect.h > height as i32 {
        return None;
    }
    Some((rect.y..rect.y + rect.h).flat_map(move |y| {
        let i = (y as usize * width + rect.x as usize) * 4;
        frame[i..i + 4 * rect.w as usize].chunks_exact(4)
    }))
}

fn horadric_title(frame: &[u8], size: (usize, usize), rect: RectI) -> Option<Box<[u8]>> {
    let mut orange = 0;
    let mut teal = 0;
    let mut ink = Vec::with_capacity((rect.w * rect.h) as usize);
    for px in title_pixels(frame, size, rect)? {
        let (b, g, r) = (px[0], px[1], px[2]);
        orange += usize::from(r.saturating_sub(b) > 128 && r.saturating_sub(g) > 48);
        teal += usize::from(g.min(b).saturating_sub(r) > 32);
        ink.push(title_ink(px));
    }
    (orange.min(teal) * 16 >= ink.len()).then(|| ink.into_boxed_slice())
}

impl ContentStamp {
    pub(super) fn matches(&self, mut current: impl Iterator<Item = [u8; 16]>) -> bool {
        self.0.iter().all(|old| {
            current.next().is_some_and(|new| {
                old.iter().zip(new)
                    .map(|(a, b)| u32::from(a.abs_diff(b))).sum::<u32>() <= 16 * 12
            })
        }) && current.next().is_none()
    }
}

pub(super) fn content_stamp(
    frame: &[u8],
    width: usize,
    height: usize,
    rect: RectI,
    screen_height: usize,
) -> ContentStamp {
    ContentStamp(text_blocks(frame, width, height, rect, screen_height).collect(), None)
}

pub(super) fn text_blocks(
    frame: &[u8],
    width: usize,
    height: usize,
    rect: RectI,
    screen_height: usize,
) -> impl Iterator<Item = [u8; 16]> + '_ {
    // Compare small groups of text edges. The broad glows behind rare text
    // should not invalidate the result, but a change to one digit should.
    let step = ((screen_height as f32 / 575.0).round() as i32).max(1);
    let left = rect.x.max(step);
    let right = (rect.x + rect.w).min(width as i32 - step);
    let top = rect.y.max(step);
    let bottom = (rect.y + rect.h).min(height as i32 - step);
    (top..bottom - 3 * step).step_by((4 * step) as usize).flat_map(move |y| {
        (left..right - 3 * step).step_by((4 * step) as usize).map(move |x| {
            std::array::from_fn(|i| {
                let x = x + step * (i as i32 % 4);
                let y = y + step * (i as i32 / 4);
                text_edge(frame, width, x, y, step)
            })
        })
    })
}

pub(super) fn text_edge(frame: &[u8], width: usize, x: i32, y: i32, step: i32) -> u8 {
    let gray = |x: i32, y: i32| {
        let i = (y as usize * width + x as usize) * 4;
        let (b, g, r) = (
            u16::from(frame[i]),
            u16::from(frame[i + 1]),
            u16::from(frame[i + 2]),
        );
        (r * 3 + g * 6 + b) / 10
    };
    let neighbors = gray(x - step, y) + gray(x + step, y) + gray(x, y - step) + gray(x, y + step);
    gray(x, y).saturating_sub(neighbors / 4) as u8
}
