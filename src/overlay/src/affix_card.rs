use crate::matcher::RectI;

mod power_label;

pub(crate) const SAMPLE_HEIGHT: usize = 384;
pub(crate) const MIN_BORDER: usize = 46;
pub(crate) const MAX_GAP: usize = 3;

// ItemTooltipTemplate (49777), MainStack and its two inset rails.
pub(crate) fn rail_widths(rows: usize) -> (usize, usize) {
    (((450 - 2 * 11) * rows / 1200).saturating_sub(2), 450 * rows / 1200 + 1)
}

#[derive(Clone, Copy)]
struct Border {
    top: usize,
    bottom: usize,
}

#[derive(Clone, Copy)]
struct Candidate {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
    score: usize,
}

impl Candidate {
    // Different trim edges of the same tooltip can be interrupted at different heights.
    fn same_rails(self, other: Self) -> bool {
        self.left.abs_diff(other.left) <= 8
            && self.right.abs_diff(other.right) <= 9
            && self.bottom.min(other.bottom) >= self.top.max(other.top) + MIN_BORDER
    }

    fn bounds(self) -> RectI {
        RectI {
            x: self.left as i32,
            y: self.top as i32,
            w: (self.right - self.left) as i32,
            h: (self.bottom - self.top) as i32,
        }
    }
}

#[derive(Default)]
pub(crate) struct CardLocator {
    size: (usize, usize),
    xs: Vec<[usize; 2]>,
    ys: Vec<[usize; 2]>,
    gray: Vec<u8>,
    color: Vec<[u8; 3]>,
    edges: Vec<u8>,
    borders: Vec<Vec<Border>>,
    candidates: Vec<Candidate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LocatedCards {
    pub hovered: RectI,
    pub equipped: Option<RectI>,
    // Snapshot this candidate's banner before another pass reuses the
    // locator's sample grid. Filtering a peer must not transfer its banner.
    hovered_banner: bool,
}

impl LocatedCards {
    pub(crate) fn lone_equipped_banner(self) -> bool {
        self.equipped.is_none() && self.hovered_banner
    }

    fn prefer_color_pair(gray: Option<Self>, color: Option<Self>) -> Option<Self> {
        color.filter(|cards| cards.equipped.is_some()).or(gray)
    }
}

// Measure the green-black metal rail above the rarity trim. The pale title
// above it is optional. OCR padding and the two body heights are unrelated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BodyEdges {
    pub left: i32,
    pub right: i32,
    pub left_top: i32,
    pub right_top: i32,
}

pub(crate) fn body_edges(
    frame: &[u8],
    (w, h): (usize, usize),
    bounds: [Option<RectI>; 2],
) -> Option<BodyEdges> {
    let focus = bounds[0]?;
    if h < 240 || frame.len() < w * h * 4 {
        return None;
    }
    let scale = |v: i32| (v * h as i32 + 720) / 1440;
    let step = (450 * h as i32 + 600) / 1200;
    let half = scale(268);
    let detect = |cx: i32, near: i32| -> Option<i32> {
        if cx < half || cx + half > w as i32 {
            return None;
        }
        let sample = |y: i32, p: i32| {
            let i = 4 * (y as usize * w + (cx + p * step / 16) as usize);
            (frame[i + 1] as i32, frame[i + 2] as i32, frame[i] as i32)
        };
        // Reject pale title strips, equipment slots and scene edges. Average
        // across the rail to tolerate ornament spikes and JPEG chroma loss.
        const PROBES: [i32; 7] = [-6, -4, -2, 0, 2, 4, 6];
        let metal = |y: i32, minimum: i32| {
            let mut total = 0;
            let mut squares = 0;
            let mut chroma = 0;
            let mut hits = 0;
            for p in PROBES {
                let (g, r, _) = sample(y, p);
                total += g;
                squares += g * g;
                chroma += g - r;
                hits += i32::from(g - r >= 3);
            }
            hits >= 5 && chroma > 28 && total >= 7 * minimum && total < 7 * 108
                // A continuous rail has much less variation than mixed scene and HUD pixels.
                && 7 * squares - total * total < 49 * 22 * 22
        };
        let lo = (near - step).max(0);
        let hi = (near + step).min(h as i32 - scale(20));
        let equipped = |&y: &i32| {
            y >= scale(32) && [-5,-3,3,5].into_iter().all(|p| {
                [18,25,32].into_iter().all(|d| {
                    let (g,r,b) = sample(y-scale(d),p);
                    g > 90 && g.max(r).max(b) - g.min(r).min(b) < 36
                })
            })
        };
        let mut rails = (lo..hi).filter(|&y| {
            let (g, r, _) = sample(y, 0);
            if g < r + 2 && {
                let (g, r, _) = sample(y, -4);
                g < r + 2
            } {
                return false;
            }
            if !metal(y, 48) || !metal(y + scale(3), 24) {
                return false;
            }
            // The metal rail and the pale equipped banner are outside
            // the animated rarity layer. Its glow can completely fill the
            // groove below them, including on the first captured frame.
            if equipped(&y) { return true; }
            let mut contrast = 0;
            let mut dark = 0;
            let mut inside = 0;
            let mut glow = 0;
            for p in PROBES {
                let groove = (scale(8)..=scale(11))
                    .map(|j| sample(y + j, p).0)
                    .min()
                    .unwrap();
                let trim = (scale(10)..=scale(18))
                    .map(|j| {
                        let (g, r, b) = sample(y + j, p);
                        g.max(r).max(b)
                    })
                    .max()
                    .unwrap();
                dark += groove;
                let (g, r, b) = sample(y + scale(20), p);
                inside += g;
                // On a bannerless Horadric card the animated teal fill can
                // be brighter than the trim. Still require the fixed metal
                // and the dark groove across the width of the card.
                glow += i32::from(g.min(b) > r + 32 && g > groove + 38);
                contrast += i32::from(trim > groove + 34);
            }
            dark < 58 * 7 && contrast >= 5 && (inside < 122 * 7 || glow >= 5)
        });
        // The character panel has its own metal rail above short equipped
        // tooltips. Prefer a verified body rail under a pale equipment banner.
        // The anchor is still the rail itself, even for bannerless items.
        let first = rails.next()?;
        if equipped(&first) { return Some(first); }
        Some(rails.find(equipped).unwrap_or(first))
    };
    let center = |r: RectI| r.x + r.w / 2;
    let other = bounds[1].unwrap_or(focus);
    let (l, r) = if center(focus) < center(other) {
        (focus, other)
    } else {
        (other, focus)
    };
    let left = detect(center(l), l.y);
    let right = if l == r { left } else { detect(center(r), r.y) };
    // Neighbors may align at the bottom instead of the top. Reserve them
    // independently of OCR, including when only one item has been read.
    // A composite capture can include our own previous card. Only reject
    // speculative neighbors, never a located item. Check the ink width on
    // a pale banner outside the HongHUD wordmark or legacy title. Unlabelled
    // items and banners clipped by the viewport remain valid.
    let neighbor = |cx: i32, near: i32| {
        // Once both items are tracked there is no third game tooltip.
        // Stash and inventory dividers can otherwise consume the last gutter.
        if bounds[1].is_some() {
            return None;
        }
        let y = detect(cx, near)?;
        // At the top of the character panel the frame can pass the metal
        // test. Its groove continues well past the presumed tooltip edge
        // into the space above the shorter, located item. A clipped tooltip
        // still counts when its groove ends at its own side rail.
        if y <= scale(8) && near > y + scale(42) {
            let inward = (center(focus) - cx).signum();
            let continues = [40, 80, 120, 160].into_iter().filter(|&offset| {
                let x = cx + inward * (half + scale(offset));
                if !(0..w as i32).contains(&x) { return false; }
                let green = |dy| frame[4 * ((y + scale(dy)) as usize * w + x as usize) + 1];
                let groove = (8..=11).map(green).min().unwrap();
                groove < 40 && green(0).max(green(3)) > groove + 20
            }).count();
            if continues >= 3 { return None; }
        }
        if y >= scale(42) {
            let green = |dx: i32, dy: i32| {
                frame[4 * ((y - dy) as usize * w + (cx + dx) as usize) + 1]
            };
            let pale = [-193, -184, 184, 193].into_iter().all(|dx| {
                [18, 25, 32].into_iter().all(|dy| green(scale(dx), scale(dy)) > 90)
            });
            if pale {
                let mut glyphs = (-scale(154)..=scale(154)).filter(|&dx| {
                    (scale(12)..=scale(39)).filter(|&dy| green(dx, dy) < 60).count()
                        >= scale(3).max(1) as usize
                });
                if let (Some(first), Some(last)) = (glyphs.next(), glyphs.next_back()) {
                    if last - first > scale(104) {
                        return None;
                    }
                }
            }
        }
        Some(y)
    };
    let extra_left = neighbor(center(l) - step, left.unwrap_or(l.y));
    let extra_right = neighbor(center(r) + step, right.unwrap_or(r.y));
    let top = left.or(right).or(extra_left).or(extra_right)?;
    Some(BodyEdges {
        left: center(l) - half - if extra_left.is_some() { step } else { 0 },
        right: center(r) + half + if extra_right.is_some() { step } else { 0 },
        left_top: extra_left.or(left).unwrap_or(top),
        right_top: extra_right.or(right).unwrap_or(top),
    })
}

impl CardLocator {
    fn retry_equipment_in_color(cursor_x: i32, candidates: usize, has_comparison: bool) -> bool {
        cursor_x < 0 && candidates >= 2 && !has_comparison
    }

    /// A merchant list can have stronger luminance rails than the actual
    /// comparison. Only retry an ambiguous pair, never a blank panel. With
    /// no cursor, the colour pass needs a unique equipped banner and both
    /// power labels. Do not use the vendor strip to invent a focus side.
    pub(crate) fn find_equipment(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        cursor_x: i32,
    ) -> Option<LocatedCards> {
        let cards = self.find::<false>(frame, size, cursor_x);
        let has_comparison = cards.is_some_and(|pair| pair.equipped.is_some());
        if !Self::retry_equipment_in_color(cursor_x, self.candidates.len(), has_comparison) {
            return cards;
        }
        LocatedCards::prefer_color_pair(cards, self.find_global(frame, size, -1))
    }

    /// Global card searches include menu, map and combat frames. A dark
    /// rectangle alone should never start the OCR worker on those pages.
    /// The label only admits candidates. OCR still has to resolve the type,
    /// numeric power, slot and current guide target.
    pub(crate) fn find_global(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        cursor_x: i32,
    ) -> Option<LocatedCards> {
        let mut cards = self.find::<true>(frame, size, cursor_x)?;
        if !power_label::present(frame, size, cards.hovered) {
            return None;
        }
        cards.equipped = cards.equipped.filter(|&r| power_label::present(frame, size, r));
        Some(cards)
    }

    pub(crate) fn find_inventory(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        cursor_x: i32,
    ) -> Option<LocatedCards> {
        let cards = self.find::<false>(frame, size, cursor_x);
        // The equipped comparison can be the only strong luminance edge.
        // Retry in color only for a missing or distant bag tooltip.
        if cards.is_none_or(|c| c.equipped.is_none()
            && cursor_x - (c.hovered.x + c.hovered.w) > size.1 as i32 / 4)
        {
            return self.find::<true>(frame, size, cursor_x).or(cards);
        }
        cards
    }

    pub(crate) fn find<const COLOR: bool>(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        cursor_x: i32,
    ) -> Option<LocatedCards> {
        self.locate::<COLOR>(frame, size, Some(cursor_x))
    }

    // Raw OCR diagnostics can inspect both regions even when their roles
    // cannot be established. This ordering never authorizes a comparison.
    #[cfg(test)]
    pub(crate) fn unordered(&mut self, frame: &[u8], size: (usize, usize)) -> Option<LocatedCards> {
        self.locate::<false>(frame, size, None)
    }

    fn locate<const COLOR: bool>(
        &mut self,
        frame: &[u8],
        (width, height): (usize, usize),
        cursor: Option<i32>,
    ) -> Option<LocatedCards> {
        let _locate = crate::telemetry::span("equipment_card_locate");
        if self.size != (width, height) {
            let rows = height.min(SAMPLE_HEIGHT);
            let cols = width * rows / height.max(1);
            self.xs = sample_positions(width, cols);
            self.ys = sample_positions(height, rows);
            self.gray.resize(rows * cols, 0);
            self.edges.resize(rows * cols, 0);
            self.borders.resize_with(cols, Vec::new);
            self.size = (width, height);
        }
        let cols = self.xs.len();
        let rows = self.ys.len();
        if cols < 3 || rows < MIN_BORDER || frame.len() < width * height * 4 {
            return None;
        }
        // The color channels are only needed to compare two neighbors on
        // the same row. Keep that row hot, retaining just gray for the banner
        // and text checks and the original column order for rail matching.
        if COLOR {
            self.color.resize(cols, [0; 3]);
        }
        let pixels = frame.as_chunks::<4>().0;
        for (sy, &[a, b]) in self.ys.iter().enumerate() {
            let top = &pixels[a * width..][..width];
            let bottom = &pixels[b * width..][..width];
            let gray = &mut self.gray[sy * cols..][..cols];
            for (sx, &[l, r]) in self.xs.iter().enumerate() {
                let [blue, green, red] = mean_bgr(top[l], top[r], bottom[l], bottom[r]);
                if COLOR {
                    gray[sx] = green;
                    self.color[sx] = [blue, green, red];
                } else {
                    gray[sx] = ((29 * blue as u16 + 150 * green as u16 + 77 * red as u16) / 256) as u8;
                }
            }
            let columns = self.edges.chunks_exact_mut(rows).skip(1);
            if COLOR {
                for (column, pair) in columns.zip(self.color.windows(3)) {
                    let [b1, g1, r1] = pair[0];
                    let [b2, g2, r2] = pair[2];
                    column[sy] = b1.abs_diff(b2).max(g1.abs_diff(g2)).max(r1.abs_diff(r2));
                }
            } else {
                for (column, pair) in columns.zip(gray.windows(3)) {
                    column[sy] = pair[0].abs_diff(pair[2]);
                }
            }
        }
        for x in 1..cols - 1 {
            find_borders(&self.edges[x * rows..][..rows], &mut self.borders[x]);
        }

        self.candidates.clear();
        // The game's UI scales with the render height. Search paired rails
        // across the entire frame, including cards away from the equipment pane.
        // ItemTooltipTemplate (49777) MainStack is 450 wide, with 11
        // units of inner padding per side. Include partial sampled edge cells.
        let (min_width, max_width) = rail_widths(rows);
        let min_span = 140 * rows / 1152;
        let strong_border = if COLOR { 3300 } else { 3000 };
        let weak_border = if COLOR { 2750 } else { 2450 };
        for left in 1..cols - 1 {
            if self.borders[left].is_empty() {
                continue;
            }
            for right in left + min_width..(left + max_width + 1).min(cols - 1) {
                for a in &self.borders[left] {
                    for b in &self.borders[right] {
                        let top = a.top.max(b.top);
                        let bottom = a.bottom.min(b.bottom);
                        if bottom < top + min_span
                            || a.top.abs_diff(b.top) > 35
                            || a.bottom.abs_diff(b.bottom) > 35
                        {
                            continue;
                        }
                        let l = &self.edges[left * rows + top..left * rows + bottom];
                        let r = &self.edges[right * rows + top..right * rows + bottom];
                        let score = l
                            .iter()
                            .zip(r)
                            .map(|(&l, &r)| usize::from(l.min(r).min(70)))
                            .sum::<usize>()
                            * 100
                            / (bottom - top);
                        let required_text_rows = if score >= strong_border { 7 } else { 12 };
                        if score >= weak_border
                            && self.has_card_interior(
                                cols,
                                left,
                                right,
                                top,
                                bottom,
                                required_text_rows,
                            )
                        {
                            self.candidates.push(Candidate {
                                left,
                                right,
                                top: a.top.min(b.top),
                                bottom: a.bottom.max(b.bottom),
                                score,
                            });
                        }
                    }
                }
            }
        }
        let strongest = *self.candidates.iter().max_by_key(|card| card.score)?;
        let pair = self.comparison(strongest).or_else(|| {
            // Leave global color searches on their existing power-label gate.
            if COLOR { return None; }
            self.recover_comparison(frame, strongest)
        });
        let Some((left, right)) = pair else {
            return Some(LocatedCards {
                hovered: self.crop(strongest, (width, height)),
                equipped: None,
                hovered_banner: self.equipped_banner(strongest, strongest.top),
            });
        };
        // A controller can move focus without moving the Windows pointer.
        // Prefer a unique equipped banner. A hidden pointer without a
        // confirmed pane is not evidence for the leftmost tooltip.
        let top = left.top.min(right.top);
        let mut banners = (self.equipped_banner(left, top), self.equipped_banner(right, top));
        if banners == (false, false) {
            banners = (self.translucent_banner(left, top), self.translucent_banner(right, top));
        }
        let left = self.crop(left, (width, height));
        let right = self.crop(right, (width, height));
        let focus_left = match banners {
            (true, false) => false,
            (false, true) => true,
            _ => match cursor {
                Some(x) if (0..width as i32).contains(&x) => x < (left.x + left.w + right.x) / 2,
                Some(_) => return None,
                None => true,
            },
        };
        let (hovered, equipped, hovered_banner) = if focus_left {
            (left, right, banners.0)
        } else {
            (right, left, banners.1)
        };
        Some(LocatedCards { hovered, equipped: Some(equipped), hovered_banner })
    }

    fn comparison(&self, item: Candidate) -> Option<(Candidate, Candidate)> {
        let other = self.candidates.iter().copied().filter(|card| {
            is_left_comparison(item.bounds(), card.bounds(), self.ys.len())
                || is_left_comparison(card.bounds(), item.bounds(), self.ys.len())
        }).max_by_key(|card| card.score)?;
        Some(if item.left < other.left { (item, other) } else { (other, item) })
    }

    // A bright lower section can outrank the complete card and start too far
    // below its neighbor to pair. Try one earlier span on the same rails. A
    // unique equipped banner and two power labels must corroborate the pair.
    fn recover_comparison(&self, frame: &[u8], fragment: Candidate) -> Option<(Candidate, Candidate)> {
        let full = self.candidates.iter().copied()
            .filter(|c| c.top + self.ys.len() / 16 < fragment.top && c.same_rails(fragment))
            .max_by_key(|c| c.score)?;
        let (left, right) = self.comparison(full)?;
        let top = left.top.min(right.top);
        (self.equipped_banner(left, top) != self.equipped_banner(right, top)
            && power_label::present(frame, self.size, self.crop(left, self.size))
            && power_label::present(frame, self.size, self.crop(right, self.size)))
            .then_some((left, right))
    }

    // A short non-set charm and its tall equipped comparison share a
    // footer rather than a header. Only on the wheel, reuse the same rail
    // candidates and require a unique banner and a cursor by the short card.
    pub(crate) fn find_talisman(
        &mut self,
        frame: &[u8],
        size: (usize, usize),
        cursor_x: i32,
    ) -> Option<LocatedCards> {
        let cards = self.find::<false>(frame, size, cursor_x)?;
        if cards.equipped.is_some() {
            return Some(cards);
        }
        let best = *self.candidates.iter().max_by_key(|c| c.score)?;
        let rows = self.ys.len();
        let from_bottom = |c: Candidate| RectI {
            y: (rows - c.bottom) as i32,
            ..c.bounds()
        };
        let pair = self.candidates.iter().copied().filter_map(|other| {
            let (left, right) = if best.left < other.left { (best, other) } else { (other, best) };
            let gap = cursor_x - (right.right * size.1 / rows) as i32;
            (right.top > left.top + rows / 16
                && (0..=size.1 as i32 / 10).contains(&gap)
                && is_left_comparison(from_bottom(left), from_bottom(right), rows))
            .then_some((left, right))
        }).max_by_key(|(left, right)| left.score + right.score);
        if let Some((left, right)) = pair {
            if self.equipped_banner(left, left.top) && !self.equipped_banner(right, right.top) {
                return Some(LocatedCards {
                    hovered: self.crop(right, size),
                    equipped: Some(self.crop(left, size)),
                    hovered_banner: false,
                });
            }
        }
        Some(cards)
    }

    fn equipped_banner(&self, card: Candidate, top: usize) -> bool {
        self.banner::<false>(card, top)
    }

    // Only use relative contrast to break an unresolved pair. A bright scene
    // can show through the lettering and part of the metal trim.
    fn translucent_banner(&self, card: Candidate, top: usize) -> bool {
        self.banner::<true>(card, top)
    }

    fn banner<const RELATIVE: bool>(&self, card: Candidate, top: usize) -> bool {
        // The pale "已装备" strip spans the card above its body. Check both
        // flanks against the dark trim and require lettering in the middle.
        // Work in the existing sample grid, including when a rail starts late.
        let width = card.right - card.left;
        let cols = self.xs.len();
        let trim = ((width + 10) / 20).max(2);
        let start = top.saturating_sub(width / 4).max(trim);
        let end = (top + width / 4).min(self.ys.len().saturating_sub(trim));
        (start..end).any(|y| {
            let row = y * cols + card.left;
            let bright = [20, 25, 30, 70, 75, 80].into_iter().filter(|&percent| {
                let i = row + width * percent / 100;
                let wing = self.gray[i - 2 * cols].min(self.gray[i + 2 * cols]);
                let border = self.gray[i - trim * cols].max(self.gray[i + trim * cols]);
                wing >= 105 && wing.saturating_sub(border) >= 35
            }).count();
            // Four of six samples still require contrast on both sides.
            let required = if RELATIVE { 4 } else { 5 };
            if bright < required {
                return false;
            }
            let center = |r: usize| &self.gray[r + width * 2 / 5..r + width * 3 / 5];
            if RELATIVE {
                // Estimate the pale backing without averaging in dark strokes.
                let lettering = |&r: &usize| {
                    let line = center(r);
                    let pale = line.iter().copied().filter(|&v| v >= 115);
                    let count = pale.clone().count();
                    if count < 4 || count * 2 < line.len() {
                        return false;
                    }
                    let backing = pale.map(usize::from).sum::<usize>() / count;
                    line.iter().filter(|&&v| usize::from(v) + 35 <= backing).count() >= 3
                };
                return [row - cols, row, row + cols].into_iter().filter(lettering).count() >= 2;
            }
            let center = center(row);
            center.iter().filter(|&&v| v < 95).count() >= 3
                && center.iter().filter(|&&v| v >= 115).count() >= 4
        })
    }

    fn crop(&self, best: Candidate, (width, height): (usize, usize)) -> RectI {
        let rows = self.ys.len();
        let scale = |n| n * height / rows;
        // One rail can be interrupted by the scene behind a translucent card.
        // Combine vertically overlapping spans from the same pair of rails.
        let mut top = best.top;
        let mut bottom = best.bottom;
        for card in &self.candidates {
            if card.same_rails(best) && card.score * 3 >= best.score * 2 {
                top = top.min(card.top);
                bottom = bottom.max(card.bottom);
            }
        }
        let x = scale(best.left.saturating_sub(4));
        let right = scale(best.right + 4).min(width);
        let y = scale(top.saturating_sub(15));
        // Keep the affix rows and footer when texture causes both long rails
        // to fragment near the middle of the tooltip.
        let bottom =
            scale((bottom + 8).max(top.saturating_sub(15) + rows * 515 / 1152)).min(height);
        RectI {
            x: x as i32,
            y: y as i32,
            w: (right - x) as i32,
            h: (bottom - y) as i32,
        }
    }

    fn has_card_interior(
        &self,
        cols: usize,
        left: usize,
        right: usize,
        top: usize,
        bottom: usize,
        required_text_rows: usize,
    ) -> bool {
        let mut dark = 0;
        let mut total = 0;
        for y in (top..bottom).step_by(6) {
            for x in (left + 6..right - 6).step_by(7) {
                dark += usize::from(self.gray[y * cols + x] < 103);
                total += 1;
            }
        }
        if total == 0 || dark * 10 < total * 7 {
            return false;
        }
        // A run of separate long rails inside the panel is characteristic of
        // the inventory grid. A tooltip has a single uninterrupted interior.
        let mut inner_rails = 0;
        let mut next_x = left + 14;
        for x in left + 14..right - 14 {
            if x >= next_x && self.borders[x].iter().any(|rail| {
                rail.bottom.min(bottom).saturating_sub(rail.top.max(top)) * 2 >= bottom - top
            }) {
                inner_rails += 1;
                if inner_rails == 3 {
                    return false;
                }
                next_x = x + 12;
            }
        }
        if !self.has_left_aligned_text(cols, left, right, top, bottom) {
            return false;
        }
        if left >= 10 && right + 10 < cols {
            // Inventory separators continue through the adjacent cells. A
            // horizontal line on a tooltip ends at its own vertical rails.
            for y in top.max(1)..bottom.min(self.ys.len() - 1) {
                let above = (y - 1) * cols;
                let below = (y + 1) * cols;
                let edge = |x| i16::from(self.gray[below + x]) - i16::from(self.gray[above + x]);
                let middle = edge((left + right) / 2);
                let same_edge = |x| edge(x) * middle.signum() >= 12;
                if middle.abs() >= 12
                    && (left - 10..left - 3).filter(|&x| same_edge(x)).count() >= 5
                    && (right + 4..right + 11).filter(|&x| same_edge(x)).count() >= 5
                {
                    let inside = (left + 5..right - 5).step_by(4);
                    if inside.clone().filter(|&x| same_edge(x)).count() * 10 >= inside.count() * 9 {
                        return false;
                    }
                }
            }
        }
        // Empty inventory cells can also have two long rails. Require a
        // scattering of bright, narrow strokes over the dark panel.
        let mut text_rows = 0;
        let inner_right = left + (right - left) * 2 / 3;
        for y in (top + 2..bottom - 2).step_by(2) {
            let mut strokes = 0;
            for x in left + 7..inner_right {
                let i = y * cols + x;
                let value = self.gray[i];
                let neighbors = (u16::from(self.gray[i - cols])
                    + u16::from(self.gray[i + cols])
                    + u16::from(self.gray[i - 1])
                    + u16::from(self.gray[i + 1]))
                    / 4;
                strokes += usize::from(value >= 81 && u16::from(value) >= neighbors + 14);
            }
            if (3..(inner_right - left) / 2).contains(&strokes) {
                text_rows += 1;
                if text_rows >= required_text_rows {
                    return true;
                }
            }
        }
        false
    }

    fn has_left_aligned_text(
        &self,
        cols: usize,
        left: usize,
        right: usize,
        top: usize,
        bottom: usize,
    ) -> bool {
        // During a switch the background and the character stats panel can
        // supply both rails. True cards have several text lines close to the
        // left rail, including the item heading and the value prefixes.
        let end = left + (right - left) / 5;
        let mut band_start = None;
        let mut last = 0;
        let mut bands = 0;
        let mut text_rows = 0;
        for y in top + 2..bottom - 2 {
            let strokes = (left + 6..end)
                .filter(|&x| {
                    let i = y * cols + x;
                    let value = u16::from(self.gray[i]);
                    let neighbors = u16::from(self.gray[i - cols])
                        + u16::from(self.gray[i + cols])
                        + u16::from(self.gray[i - 1])
                        + u16::from(self.gray[i + 1]);
                    value >= 112 && (value - 19) * 4 >= neighbors
                })
                .take(3)
                .count();
            if strokes < 3 {
                continue;
            }
            if let Some(first) = band_start {
                if y > last + 2 {
                    bands += usize::from(last > first);
                    band_start = Some(y);
                }
            } else {
                band_start = Some(y);
            }
            last = y;
            text_rows += 1;
            if text_rows >= 8
                && bands + usize::from(band_start.is_some_and(|first| last > first)) >= 2
            {
                return true;
            }
        }
        false
    }
}

pub(crate) fn is_left_comparison(left: RectI, right: RectI, screen_height: usize) -> bool {
    let gap = right.x - (left.x + left.w);
    let overlap = (right.y + right.h).min(left.y + left.h) - right.y.max(left.y);
    let scale = screen_height as i32;
    right.x > left.x
        && (-scale / 32..=scale / 25).contains(&gap)
        && left.y.abs_diff(right.y) <= (screen_height / 16) as u32
        && overlap * 3 >= left.h.min(right.h) * 2
}

// Four samples of each channel sum to at most 1020. Sixteen bits of separation
// let blue and red share one integer sum with the same truncation as
// three independent means. Alpha never enters either sum.
#[inline]
fn mean_bgr(a: [u8; 4], b: [u8; 4], c: [u8; 4], d: [u8; 4]) -> [u8; 3] {
    let [a, b, c, d] = [a, b, c, d].map(u32::from_le_bytes);
    let sum = |mask| (a & mask) + (b & mask) + (c & mask) + (d & mask);
    let br = sum(0x00ff_00ff);
    [(br >> 2) as u8, (sum(0x0000_ff00) >> 10) as u8, (br >> 18) as u8]
}

fn sample_positions(length: usize, count: usize) -> Vec<[usize; 2]> {
    (0..count)
        .map(|i| {
            [
                (4 * i + 1) * length / (4 * count),
                (4 * i + 3) * length / (4 * count),
            ]
        })
        .collect()
}

// SSE2 is part of the x64 baseline. Compare unsigned bytes in groups,
// then walk set bits from top to bottom in the original order.
#[inline]
fn border_hits(block: &[u8; 16]) -> u32 {
    use std::arch::x86_64::*;
    // The array guarantees all 16 bytes are in bounds, without alignment.
    unsafe {
        let values = _mm_loadu_si128(block.as_ptr().cast());
        let threshold = _mm_set1_epi8(15);
        _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_min_epu8(values, threshold), threshold)) as u32
    }
}

fn find_borders(line: &[u8], borders: &mut Vec<Border>) {
    borders.clear();
    let mut top = 0;
    let mut last = 0;
    let mut hits = 0;
    let mut hit = |y| {
        if hits > 0 && y > last + MAX_GAP + 1 {
            finish_border(borders, top, last + 1, hits);
            hits = 0;
        }
        if hits == 0 {
            top = y;
        }
        last = y;
        hits += 1;
    };
    let (blocks, tail) = line.as_chunks::<16>();
    for (i, block) in blocks.iter().enumerate() {
        let mut mask = border_hits(block);
        while mask != 0 {
            hit(i * 16 + mask.trailing_zeros() as usize);
            mask &= mask - 1;
        }
    }
    for (i, &edge) in tail.iter().enumerate() {
        if edge >= 15 { hit(blocks.len() * 16 + i); }
    }
    finish_border(borders, top, last + 1, hits);
}

fn finish_border(borders: &mut Vec<Border>, top: usize, bottom: usize, hits: usize) {
    let span = bottom - top;
    if span >= MIN_BORDER && hits * 5 >= span * 3 {
        borders.push(Border { top, bottom });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_means_preserve_integer_rounding_and_ignore_alpha() {
        // Exhaust the possible sum in one lane while the adjacent lane
        // counts down and the unused high byte changes independently.
        for sum in 0u16..=4 * 255 {
            let values: [[u8; 4]; 4] = std::array::from_fn(|i| {
                let x = sum.saturating_sub(255 * i as u16).min(255) as u8;
                [x, x.rotate_left(3), 255 - x, !x.rotate_left(1)]
            });
            let mean = std::array::from_fn(|i| (values.iter().map(|v| u16::from(v[i])).sum::<u16>() / 4) as u8);
            let [a, b, c, d] = values;
            assert_eq!(mean_bgr(a, b, c, d), mean);
        }
    }

    #[test]
    fn border_mask_uses_the_original_unsigned_threshold_in_every_lane() {
        for value in u8::MIN..=u8::MAX {
            let lanes = std::array::from_fn(|i| value.wrapping_add(31u8.wrapping_mul(i as u8)));
            let expected = lanes.iter().enumerate().fold(0, |v, (i, &n)| v | (u32::from(n >= 15) << i));
            assert_eq!(border_hits(&lanes), expected);
        }
    }

    const SIZE: (usize, usize) = (1080, 720);

    fn paint_card(frame: &mut [u8], left: usize, top: usize, with_text: bool) {
        let pixel = |frame: &mut [u8], x, y, value| {
            let start = (y * SIZE.0 + x) * 4;
            frame[start..start + 3].fill(value);
        };
        for y in top..top + 260 {
            for x in left..left + 264 {
                let rail = x < left + 4 || x >= left + 260;
                let text =
                    with_text && x > left + 20 && x < left + 126 && x % 8 < 3 && (y - top) % 25 < 6;
                pixel(frame, x, y, if rail || text { 205 } else { 36 });
            }
        }
    }

    #[test]
    fn finds_a_card_on_the_left_and_ignores_an_empty_panel() {
        let mut frame = vec![142; SIZE.0 * SIZE.1 * 4];
        paint_card(&mut frame, 690, 330, false);
        let mut locator = CardLocator::default();
        assert!(locator.find::<false>(&frame, SIZE, 920).is_none());
        paint_card(&mut frame, 58, 145, true);
        let card = locator.find::<false>(&frame, SIZE, 920).unwrap();
        assert!((43..=64).contains(&card.hovered.x));
        assert!(card.hovered.y <= 145 && card.hovered.y + card.hovered.h >= 405);
    }

    #[test]
    fn ignores_a_stats_panel_whose_text_is_inset_from_the_candidate_rail() {
        let mut frame = vec![142; SIZE.0 * SIZE.1 * 4];
        let (left, top) = (420, 145);
        paint_card(&mut frame, left, top, false);
        for y in top + 12..top + 250 {
            for x in left + 78..left + 155 {
                if x % 8 < 3 && (y - top) % 25 < 6 {
                    let start = (y * SIZE.0 + x) * 4;
                    frame[start..start + 3].fill(205);
                }
            }
        }
        let mut locator = CardLocator::default();
        assert!(locator.find::<false>(&frame, SIZE, 920).is_none());
        paint_card(&mut frame, 58, 145, true);
        assert!(locator
            .find::<false>(&frame, SIZE, 920)
            .is_some_and(|card| card.hovered.x < 100));
    }

    #[test]
    fn ignores_a_grid_even_when_its_icons_resemble_text() {
        let mut frame = vec![142; SIZE.0 * SIZE.1 * 4];
        let (left, top) = (690, 330);
        paint_card(&mut frame, left, top, true);
        for y in top..top + 260 {
            for rail in [left + 51, left + 103, left + 155, left + 207] {
                for x in rail..rail + 4 {
                    let start = (y * SIZE.0 + x) * 4;
                    frame[start..start + 3].fill(205);
                }
            }
        }
        assert!(CardLocator::default().find::<false>(&frame, SIZE, 920).is_none());
    }

    #[test]
    fn inventory_recovers_chromatic_rails_beside_a_stronger_comparison() {
        let mut frame = vec![142; SIZE.0 * SIZE.1 * 4];
        paint_card(&mut frame, 182, 140, true);
        paint_card(&mut frame, 464, 164, true);
        for y in 164..424 {
            for x in (464..468).chain(724..728) {
                let i = (y * SIZE.0 + x) * 4;
                frame[i..i + 3].copy_from_slice(&[255, 12, 0]);
            }
        }
        let mut locator = CardLocator::default();
        let cards = locator.find_inventory(&frame, SIZE, 785).unwrap();
        assert!((449..=471).contains(&cards.hovered.x));
        assert!(cards.equipped.unwrap().x < cards.hovered.x);
    }

    #[test]
    fn color_retry_requires_ambiguous_candidates_without_a_cursor_or_pair() {
        let retry = CardLocator::retry_equipment_in_color;
        assert!(!retry(-1, 0, false));
        assert!(!retry(-1, 1, false));
        for candidates in [2, 3] {
            // No result and a lone focus card both lack a comparison.
            assert!(retry(-1, candidates, false));
            assert!(!retry(-1, candidates, true));
            assert!(!retry(0, candidates, false));
            assert!(!retry(1, candidates, false));
        }
    }

    #[test]
    fn color_retry_keeps_the_selected_pass_banner() {
        // Only exercise ownership of a decision. No pixels or screen geometry.
        let single = |hovered_banner| LocatedCards {
            hovered: RectI::default(),
            equipped: None,
            hovered_banner,
        };
        for worn in [false, true] {
            let gray = single(worn);
            let other = single(!worn);
            for retry in [None, Some(other)] {
                let kept = LocatedCards::prefer_color_pair(Some(gray), retry).unwrap();
                assert_eq!(kept, gray);
                assert_eq!(kept.lone_equipped_banner(), worn);
                assert_eq!(LocatedCards::prefer_color_pair(None, retry), None);
            }
            let pair = LocatedCards { equipped: Some(RectI::default()), ..other };
            assert!(!pair.lone_equipped_banner());
            for initial in [None, Some(gray)] {
                assert_eq!(LocatedCards::prefer_color_pair(initial, Some(pair)), Some(pair));
            }
        }
    }

    #[test]
    fn two_tracked_items_leave_no_third_comparison() {
        let size = (2560, 1440);
        let mut frame = vec![0u8; size.0 * size.1 * 4];
        for x in 131..1747 {
            for y in 440..448 {
                frame[4 * (y * size.0 + x) + 1] = 64;
            }
            frame[4 * (454 * size.0 + x) + 2] = 185;
        }
        let item = |x| Some(RectI { x, y: 378, w: 536, h: 730 });
        let edges = body_edges(&frame, size, [item(1211), item(671)]).unwrap();
        assert_eq!((edges.left, edges.right), (671, 1747));
    }

    #[test]
    fn prefers_the_main_card_when_a_comparison_is_visible_on_its_left() {
        let mut frame = vec![142; SIZE.0 * SIZE.1 * 4];
        paint_card(&mut frame, 182, 140, true);
        paint_card(&mut frame, 464, 164, true);
        // Dim the main card's rails while keeping its text unchanged.
        for y in 164..424 {
            for x in (464..468).chain(724..728) {
                let start = (y * SIZE.0 + x) * 4;
                frame[start..start + 3].fill(183);
            }
        }
        let card = CardLocator::default().find::<false>(&frame, SIZE, 920).unwrap();
        assert!((449..=471).contains(&card.hovered.x));
        let equipped = card.equipped.unwrap();
        assert!((167..=189).contains(&equipped.x));

        let stash = CardLocator::default().find::<false>(&frame, SIZE, 110).unwrap();
        assert_eq!(stash.hovered, equipped);
        assert_eq!(stash.equipped, Some(card.hovered));
    }

    #[test]
    fn rail_without_a_banner_and_separate_comparison_height() {
        let size=(2560,1440);
        let mut frame=vec![0u8;size.0*size.1*4];
        let focus=RectI{x:1790,y:360,w:550,h:970};
        let bounds=[Some(focus),None];
        assert_eq!(body_edges(&frame,size,bounds),None);
        for (x,y) in [(1798,419),(1258,265)] {
            for j in 0..8 {
                for i in x..x+536 {frame[4*((y+j)*size.0+i)+1]=64;}
            }
            for i in x..x+536 {frame[4*((y+14)*size.0+i)+2]=185;}
            let edge=body_edges(&frame,size,bounds).unwrap();
            assert_eq!(edge.left_top,y as i32);
            assert_eq!(edge.right_top,419);
            assert!(edge.left<=x as i32);
        }
        // An equipped banner must still reserve the neighbor. A captured
        // guide banner at the same location must not move the anchor.
        for (half, expected) in [(44, 265), (60, 419), (170, 419)] {
            for y in 225..255 {
                for x in 1320usize..1730 {
                    frame[4 * (y * size.0 + x) + 1] =
                        if x.abs_diff(1525) <= half { 15 } else { 155 };
                }
            }
            assert_eq!(body_edges(&frame, size, bounds).unwrap().left_top, expected);
        }
    }

    #[test]
    fn character_frame_above_equipped_chest_is_not_a_second_card() {
        let size = (2560, 1440);
        let mut frame = vec![0u8; size.0 * size.1 * 4];
        let chest = RectI { x: 1383, y: 161, w: 544, h: 836 };
        let mut rail = |x0: usize, x1: usize, y: usize| {
            for x in x0..x1 {
                for j in 0..8 {
                    frame[4 * ((y + j) * size.0 + x) + 1] = 64;
                }
                frame[4 * ((y + 14) * size.0 + x) + 2] = 185;
            }
        };
        rail(1387, 1923, 274);
        rail(1610, 2560, 1);
        for dx in [-12, 0, 6, 10, 20] {
            let bounds = [Some(RectI { x: chest.x + dx, ..chest }), None];
            let edges = body_edges(&frame, size, bounds).unwrap();
            assert_eq!((edges.right, edges.right_top), (1923 + dx, 274));
        }
        // A real neighboring card clipped by the top of the viewport
        // must still reserve space, even before OCR has read it.
        for y in 0..20 {
            frame[4 * (y * size.0 + 1610)..4 * (y * size.0 + 1927)].fill(0);
        }
        let edges = body_edges(&frame, size, [Some(chest), None]).unwrap();
        assert_eq!((edges.right, edges.right_top), (2463, 1));
    }

    #[test]
    fn moving_glow_does_not_change_the_rail_with_or_without_a_banner() {
        let size = (2560, 1440);
        let bounds = [Some(RectI { x: 1398, y: 52, w: 537, h: 964 }), None];
        let mut pixels = vec![0; size.0 * size.1 * 4];
        let mut fill = |start: usize, end: usize, rgb: [u8; 3]| {
            for y in start..end {
                for x in 1400..1934 {
                    let i = 4 * (y * size.0 + x);
                    pixels[i..i+3].copy_from_slice(&rgb);
                }
            }
        };
        fill(242, 250, [73, 76, 64]);
        fill(250, 251, [34, 39, 19]);
        for banner in [false, true] {
            for phase in 0..8 {
                for y in 205..370 {
                    for x in 1400..1934 {
                        let i = 4 * (y * size.0 + x);
                        if y < 239 && banner {
                            pixels[i..i+3].fill(156);
                        } else if y > 250 || (banner && y == 250) {
                            let g = 120 + ((x + y + phase * 25) % 72) as u8;
                            pixels[i..i+3].copy_from_slice(&[g - 12, g, 38]);
                        }
                    }
                }
                let edge = body_edges(&pixels, size, bounds).unwrap();
                assert_eq!((edge.left_top, edge.right_top), (242, 242));
            }
        }
    }

    #[test]
    fn equipment_rail_wins_over_character_panel_trim() {
        let size = (2048, 1152);
        let mut frame = vec![0u8; size.0 * size.1 * 4];
        let bounds = [Some(RectI { x: 1508, y: 116, w: 430, h: 900 }), None];
        for top in [57, 223] {
            for x in 1510..1935 {
                for y in top..top + 6 {
                    frame[4 * (y * size.0 + x) + 1] = 64;
                }
                frame[4 * ((top + 11) * size.0 + x) + 2] = 185;
            }
        }
        for y in 190..215 {
            for x in 1520..1925 {
                let i = 4 * (y * size.0 + x);
                frame[i..i+3].fill(156);
            }
        }
        assert_eq!(body_edges(&frame, size, bounds).unwrap().left_top, 223);
    }

    #[test]
    fn helm_ignores_scene_at_screen_top() {
        let image = fixture("25cq-helm.png");
        let size = (image.width() as usize, image.height() as usize);
        let bounds = [Some(RectI { x: 1270, y: 0, w: 592, h: 1316 }), None];
        let edges = body_edges(&image, size, bounds).unwrap();
        assert!((164..=170).contains(&edges.left_top), "{edges:?}");
    }

    fn fixture(name: &str) -> image::RgbaImage {
        let mut image = image::open(std::path::Path::new("../../test/fixtures").join(name))
            .unwrap().into_rgba8();
        for pixel in image.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        image
    }

    fn check_focus(locator: &mut CardLocator, image: &image::RgbaImage, focus_left: bool) {
        let size = (image.width() as usize, image.height() as usize);
        for cursor in [0, size.0 as i32 - 1] {
            let cards = locator.find::<false>(image, size, cursor).expect("missing focus card");
            let equipped = cards.equipped.expect("missing equipped card");
            assert_eq!(cards.hovered.x < equipped.x, focus_left, "{size:?} {cursor}: {cards:?}");
        }
    }

    #[test]
    fn a_single_equipped_banner_overrides_an_unrelated_cursor_on_either_side() {
        // Build pairs from the tuning split's single equipped tooltips. Remove
        // just one banner so neither the title nor card contents reveal focus.
        for (name, strip) in [("25cq-helm.png", 101..180), ("25cq-pants.png", 291..370)] {
            let mut pair = fixture(name);
            let size = (pair.width() as usize, pair.height() as usize);
            let (left, right, width) = (662, 1268, 600);
            for row in pair.as_mut().chunks_exact_mut(size.0 * 4) {
                row.copy_within(right * 4..(right + width) * 4, left * 4);
            }
            let mut locator = CardLocator::default();
            for focus in [left, right] {
                let mut frame = pair.clone();
                for y in strip.clone() {
                    let start = (y * size.0 + focus) * 4;
                    frame.as_mut()[start..start + width * 4].fill(30);
                }
                check_focus(&mut locator, &frame, focus == left);
                let small = image::imageops::resize(
                    &frame, pair.width() / 2, pair.height() / 2, image::imageops::FilterType::Triangle,
                );
                check_focus(&mut locator, &small, focus == left);
            }
            // Conflicting evidence is insufficient to override the mouse.
            for (cursor, focus_left) in [(0, true), (size.0 as i32 - 1, false)] {
                let cards = locator.find::<false>(&pair, size, cursor).unwrap();
                assert_eq!(cards.hovered.x < cards.equipped.unwrap().x, focus_left);
            }
        }
    }

    #[test]
    fn controller_focus_does_not_follow_the_mouse_in_the_holdout() {
        let mut locator = CardLocator::default();
        check_focus(&mut locator, &fixture("controller-inventory.jpg"), false);
        check_focus(&mut locator, &fixture("controller-stash.jpg"), true);

        let smith = fixture("blacksmith-compare.jpg");
        let size = (smith.width() as usize, smith.height() as usize);
        let cards = locator.find::<false>(&smith, size, 925).unwrap();
        assert!(cards.hovered.x > cards.equipped.unwrap().x);
    }

    #[test]
    fn a_panel_with_an_offset_header_is_not_a_comparison_card() {
        let left = RectI { x: 200, y: 20, w: 420, h: 800 };
        let right = RectI { x: 620, y: 140, w: 420, h: 600 };
        assert!(!is_left_comparison(left, right, 1152));
    }
}

#[cfg(test)]
impl CardLocator {
    pub(crate) fn verify_card_probe(
        &mut self,
        words: &[u32],
        frame: &[u8],
        size: (usize, usize),
        id: &str,
    ) -> (usize, usize) {
        self.find::<true>(frame, size, -1);
        let cols = self.xs.len();
        let rows = self.ys.len();
        assert_eq!(rows, 384);
        let mut checks = 0;
        let mut spans = 0;
        for x in 0..cols {
            for y in 0..rows {
                let v = words[(y / 16) * cols + x];
                assert_eq!(
                    self.gray[y * cols + x] < 103,
                    (v >> (16 + y % 16)) & 1 == 1,
                    "{id}: dark {x} {y}"
                );
                if x != 0 && x + 1 < cols {
                    assert_eq!(
                        self.edges[x * rows + y] >= 15,
                        (v >> (y % 16)) & 1 == 1,
                        "{id}: hit {x} {y}"
                    );
                }
            }
            if x == 0 || x + 1 == cols {
                continue;
            }
            let accepted = &self.borders[x];
            let base = 24 * cols + x;
            assert_eq!(words[base] as usize, accepted.len(), "{id}: count {x}");
            checks += 1;
            for (j, b) in accepted.iter().enumerate() {
                assert_eq!(
                    words[base + (j + 1) * cols] as usize,
                    b.top | (b.bottom << 16),
                    "{id}: span {x} {j}"
                );
                spans += 1;
            }
        }
        (checks, spans)
    }
}
