#[cfg(test)]
mod tests;

use super::{CardTrack, OcrLine, OpeningCard, RectI};
use std::collections::VecDeque;

// Session-local, focused bag card only. Never retain a translated view or
// a target decision. A hit goes through finish_scan with today's targets.
#[derive(Default)]
pub(super) struct History(VecDeque<Entry>);

struct Entry {
    client: (usize, usize),
    cell: (i32, i32),
    crop: RectI,
    region: RectI,
    pixels: Vec<u8>,
    lines: Vec<OcrLine>,
}

impl History {
    pub(super) fn remember(
        &mut self,
        client: (usize, usize),
        cell: (i32, i32),
        crop: RectI,
        mut lines: Vec<OcrLine>,
        pixels: &[u8],
        track: &CardTrack,
    ) {
        self.0.retain(|entry| entry.cell != cell);
        let (Some(cache), Some(view)) = (&track.cached, track.active()) else {
            return;
        };
        if track.issue.is_some()
            || !view.complete
            || !view.has_affix_body
            || cache.offset != (0, 0)
            || !same_rails(cache.bounds, crop)
            || crop.w <= 0
        {
            return;
        }
        if !super::calibrated_fade(client) {
            // Outside the recorded fade profile require the entire original
            // crop, including padding, at identical client coordinates.
            if cache.bounds != crop
                || lines.is_empty()
                || crop.h <= 0
                || pixels.len() != crop.w as usize * crop.h as usize * 4
                || pixels.len() > 3 * 1024 * 1024
            {
                return;
            }
            if self.0.len() == 3 {
                self.0.pop_front();
            }
            self.0.push_back(Entry {
                client,
                cell,
                crop,
                region: crop,
                pixels: pixels.to_vec(),
                lines,
            });
            return;
        }
        // The locator includes animated scenery above the title and a
        // narrow rim below the footer. The left padding can also include the
        // animated comparison. Keep a gutter before the leftmost glyph,
        // including empty rows, icons, signs and colored change lines.
        let top = (view.title_rect.y - crop.y - 8).max(0);
        let bottom = lines
            .iter()
            .map(|l| l.y + l.h)
            .max()
            .unwrap_or(0)
            .max(crop.h - 16);
        lines.retain(|line| line.y >= top);
        if lines.is_empty()
            || bottom > crop.h
            || bottom <= top
            || pixels.len() != crop.w as usize * crop.h as usize * 4
        {
            return;
        }
        // The side rails can include the neighboring card or animated world.
        // Never cut into a retained OCR box, even one near a screen edge.
        let left = lines
            .iter()
            .map(|l| l.x)
            .min()
            .unwrap()
            .min(view.title_rect.x - crop.x - 32)
            .clamp(0, 50);
        let right = lines
            .iter()
            .map(|l| l.x + l.w)
            .max()
            .unwrap()
            .max(crop.w - 12);
        if right > crop.w || right <= left {
            return;
        }
        let region = RectI {
            x: crop.x + left,
            y: crop.y + top,
            w: right - left,
            h: bottom - top,
        };
        let bytes = region.w as usize * region.h as usize * 4;
        if bytes > 3 * 1024 * 1024 {
            return;
        }
        let mut body = Vec::with_capacity(bytes);
        for row in rows(pixels, crop, region) {
            body.extend_from_slice(row);
        }
        if self.0.len() == 3 {
            self.0.pop_front();
        }
        self.0.push_back(Entry {
            client,
            cell,
            crop,
            region,
            pixels: body,
            lines,
        });
    }

    pub(super) fn lookup(
        &self,
        client: (usize, usize),
        cell: (i32, i32),
        crop: RectI,
        pixels: &[u8],
        opaque: bool,
    ) -> Option<Vec<OcrLine>> {
        let entry = self.matching(client, cell, crop, crop, pixels, opaque)?;
        // Rebase local OCR boxes when the top padding moves.
        let dy = entry.crop.y - crop.y;
        let mut lines = entry.lines.clone();
        for line in &mut lines {
            line.y += dy;
        }
        Some(lines)
    }

    pub(super) fn confirm(
        &self,
        client: (usize, usize),
        cell: (i32, i32),
        card: &OpeningCard,
        frame: &[u8],
    ) -> bool {
        let source = RectI {
            x: 0,
            y: 0,
            w: client.0 as i32,
            h: client.1 as i32,
        };
        self.matching(
            client,
            cell,
            card.bounds,
            source,
            frame,
            card.sample.white == 4,
        )
        .is_some()
    }

    // Both the copied crop at dispatch and the live frame at delivery are
    // compared to the original OCR pixels. Never accumulate a noise budget
    // by comparing subsequent cache hits to one another.
    fn matching(
        &self,
        client: (usize, usize),
        cell: (i32, i32),
        crop: RectI,
        source: RectI,
        pixels: &[u8],
        opaque: bool,
    ) -> Option<&Entry> {
        let entry = self
            .0
            .iter()
            .find(|e| e.client == client && e.cell == cell)?;
        let calibrated = super::calibrated_fade(client);
        let registered = if calibrated {
            opaque && same_rails(entry.crop, crop)
        } else {
            entry.crop == crop
        };
        if !registered {
            return None;
        }
        let region = entry.region;
        if region.y < crop.y
            || region.y + region.h > crop.y + crop.h
            || region.x < source.x
            || region.y < source.y
            || region.x + region.w > source.x + source.w
            || region.y + region.h > source.y + source.h
            || pixels.len() != source.w as usize * source.h as usize * 4
        {
            return None;
        }
        if !calibrated && source == crop {
            return (entry.pixels == pixels).then_some(entry);
        }
        // No average error budget. Even one pixel outside the observed
        // compositor noise envelope invalidates the entire candidate.
        let previous = entry.pixels.chunks_exact(region.w as usize * 4);
        rows(pixels, source, region)
            .zip(previous)
            .all(|(a, b)| if calibrated { same_body(a, b) } else { a == b })
            .then_some(entry)
    }
}

fn rows(pixels: &[u8], crop: RectI, region: RectI) -> impl Iterator<Item = &[u8]> {
    let x = (region.x - crop.x) as usize * 4;
    let y = (region.y - crop.y) as usize;
    pixels
        .chunks_exact(crop.w as usize * 4)
        .skip(y)
        .take(region.h as usize)
        .map(move |row| &row[x..x + region.w as usize * 4])
}

fn same_rails(a: RectI, b: RectI) -> bool {
    a.x == b.x && a.w == b.w && a.y + a.h == b.y + b.h && a.y.abs_diff(b.y) <= 64
}

fn same_body(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.chunks(256).zip(b.chunks(256)).all(|(a, b)| {
            a.iter()
                .zip(b)
                .fold(0u8, |max, (&x, &y)| max.max(x.abs_diff(y)))
                <= 3
        })
}
