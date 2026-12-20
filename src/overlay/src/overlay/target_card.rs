use super::native_item::{Atlas, Item, Layout};
use super::*;
use crate::{affix::TargetMark, matcher::RectI};
use std::{
    cell::OnceCell,
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant, SystemTime},
};
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, WaitForSingleObject},
    },
};
type Key = (u64, usize, usize);
struct Entry {
    key: Key,
    stamp: SystemTime,
    generation: u64,
    item: Item,
    layout: OnceCell<Option<Layout>>,
}
impl Entry {
    fn new(key: Key, stamp: SystemTime, item: Item) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        // A fresh decode gets a new identity even for an unchanged slot.
        // Moving an entry in the LRU must preserve its painted texture.
        Self {
            key,
            stamp,
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
            item,
            layout: OnceCell::default(),
        }
    }
}
struct Signal(HANDLE);
impl Signal {
    fn open(dir: &Path) -> Option<Self> {
        let name = HSTRING::from(crate::card_event::event_name(dir));
        unsafe { CreateEventW(None, false, false, &name).ok().map(Self) }
    }
    fn changed(&self) -> bool {
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}
impl Drop for Signal {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
type ResultCard = Option<(SystemTime, Item)>;
struct Request {
    key: Key,
    path: PathBuf,
    previous: Option<SystemTime>,
    reply: mpsc::Sender<ResultCard>,
}
impl Request {
    fn load(&self, atlas: &mut Atlas) -> ResultCard {
        let meta = fs::metadata(&self.path).ok()?;
        let stamp = meta.modified().ok()?;
        if self.previous == Some(stamp) || meta.len() > 128 * 1024 {
            return None;
        }
        let bytes = fs::read(&self.path).ok()?;
        Some((stamp, atlas.read(&bytes, self.key)?))
    }
}

#[derive(Default)]
pub(super) struct Cache {
    directory: Option<PathBuf>,
    key: Option<Key>,
    checked: Option<Instant>,
    stamp: Option<SystemTime>,
    pending: Option<mpsc::Receiver<ResultCard>>,
    card: Option<Entry>,
    recent: VecDeque<Entry>,
    art: std::cell::RefCell<Option<super::native_item::Art>>,
    missing_brush: OnceCell<ID2D1SolidColorBrush>,
    signal: Option<Signal>,
    worker: Option<mpsc::SyncSender<Request>>,
}

impl Cache {
    fn set_directory(&mut self, dir: &Path) {
        if self.directory.as_deref() != Some(dir) {
            *self = Self {
                directory: Some(dir.to_owned()),
                ..Self::default()
            };
        }
    }
    pub(super) fn target_changed(&mut self) {
        self.art.get_mut().take();
        self.missing_brush.take();
    }
    fn trim(&mut self) {
        // Shared Arc images count once, even when all slots use one skin.
        let mut seen = std::collections::HashSet::new();
        let mut remaining = 24 * 1024 * 1024usize;
        let keep = self
            .card
            .iter()
            .chain(&self.recent)
            .take(12)
            .take_while(|entry| {
                entry.item.asset_sizes().all(|(key, size)| {
                    if !seen.insert(key) {
                        return true;
                    }
                    if size > remaining {
                        return false;
                    }
                    remaining -= size;
                    true
                })
            })
            .count();
        self.recent
            .truncate(keep.saturating_sub(usize::from(self.card.is_some())));
    }
    fn select(&mut self, key: Key) -> bool {
        let redraw = self.card.is_some();
        self.pending = None;
        self.checked = None;
        self.stamp = None;
        if self.key.is_some_and(|old| old.0 == key.0 && old.1 == key.1) {
            if let Some(entry) = self.card.take() {
                self.recent.push_front(entry);
            }
            if let Some(index) = self.recent.iter().position(|entry| entry.key == key) {
                self.card = self.recent.remove(index);
                self.stamp = self.card.as_ref().map(|entry| entry.stamp);
            }
        } else {
            self.card = None;
            self.recent.clear();
        }
        self.key = Some(key);
        redraw || self.card.is_some()
    }
    fn request(&mut self, key: Key, path: PathBuf) {
        if self.worker.is_none() {
            let (tx, rx) = mpsc::sync_channel::<Request>(1);
            if std::thread::Builder::new()
                .name("target-card".into())
                .spawn(move || {
                    let mut atlas = Atlas::default();
                    while let Ok(job) = rx.recv() {
                        let _ = job.reply.send(job.load(&mut atlas));
                    }
                })
                .is_err()
            {
                return;
            }
            self.worker = Some(tx);
        }
        let (reply, rx) = mpsc::channel();
        let request = Request {
            key,
            path,
            previous: self.stamp,
            reply,
        };
        match self.worker.as_ref().unwrap().try_send(request) {
            Ok(()) => self.pending = Some(rx),
            Err(mpsc::TrySendError::Full(_)) => self.checked = None,
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.worker = None;
                self.checked = None;
            }
        }
    }
}

pub(super) fn target_bounds(
    feedback: Feedback,
    width: i32,
    height: i32,
    card_height: u32,
) -> Option<RectI> {
    let base = super::native_item::WIDTH as i32;
    // Small client captures need the same proportional width as the game.
    // A fixed 276 px minimum pushes the card into the top of a 576p view.
    let preferred = ((base * height + 720) / 1440).clamp(160, 1072);
    let minimum = (preferred * 65 / 100).clamp(144, 276);
    let mut fallback = None;
    (0..=7)
        .find_map(|step| {
            let w = preferred * (100 - step * 5) / 100;
            if w < minimum {
                return None;
            }
            let h = (w * card_height as i32 + base - 1) / base;
            let mut rect = feedback.details((width, height), (w, h))?;
            if let Some(edges) = feedback.body_edges {
                let edge = if rect.x + w <= edges.left {
                    edges.left_top
                } else if rect.x >= edges.right {
                    edges.right_top
                } else {
                    return None;
                };
                // The first solid row of the metal crossbar is at y=61 in the
                // native texture. Keep it level even without a title on the item.
                let y = edge - (super::native_item::BODY_RAIL_Y * w + base / 2) / base;
                rect.y = y.clamp(0, height * 7 / 8 - h);
                if rect.y != y {
                    fallback.get_or_insert(rect);
                    return None;
                }
            }
            Some(rect)
        })
        .or(fallback)
}

impl Direct2DOverlay {
    pub(crate) fn card_ready(&self) -> bool {
        self.target_card.card.is_some()
    }
    pub(crate) fn update_target_card(
        &mut self,
        dir: Option<&Path>,
        revision: u64,
        view: Option<&AffixView>,
    ) -> bool {
        let Some((dir, view)) = dir.zip(view).filter(|(_, v)| {
            self.affix_details && v.rune_summary.is_none() && v.talisman_summary.is_none()
        }) else {
            return false;
        };
        let key = (revision, self.variant_idx, view.target_index);
        let cache = &mut self.target_card;

        let old = cache.card.is_some();
        cache.set_directory(dir);
        let mut redraw = old && cache.card.is_none();
        if cache.key != Some(key) {
            redraw |= cache.select(key);
        }
        if let Some(rx) = &cache.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return redraw,
                Ok(Some((stamp, item))) => {
                    cache.card = Some(Entry::new(key, stamp, item));
                    cache.stamp = Some(stamp);
                    cache.trim();
                    redraw = true;
                }
                _ => {}
            }
            cache.pending = None;
        }
        if cache.signal.is_none() {
            cache.signal = Signal::open(dir);
        }
        let interval = if cache.card.is_some() && cache.signal.is_some() {
            Duration::from_secs(10)
        } else {
            Duration::from_millis(350)
        };
        if !cache.signal.as_ref().is_some_and(Signal::changed)
            && cache.checked.is_some_and(|t| t.elapsed() < interval)
        {
            return redraw;
        }
        cache.checked = Some(Instant::now());
        cache.request(key, dir.join(format!("target-{}.card", key.2)));
        redraw
    }

    pub(super) unsafe fn draw_target_card(
        &self,
        view: &AffixView,
        feedback: Feedback,
        variant: &crate::build_data::BuildVariant,
    ) -> Option<RectI> {
        if view.rune_summary.is_some() || view.talisman_summary.is_some() {
            return None;
        }
        let entry = self.target_card.card.as_ref()?;
        if entry.key.1 != self.variant_idx || entry.key.2 != view.target_index {
            return None;
        }
        let card = entry
            .layout
            .get_or_init(|| entry.item.layout(&self.dwrite_factory))
            .as_ref()?;
        let target = variant.gear_affixes.get(view.target_index)?;
        let base = super::native_item::WIDTH as i32;
        let rect = target_bounds(feedback, self.width, self.height, card.height)?;
        let left = rect.x as f32;
        let top = rect.y as f32;
        let right = (rect.x + rect.w) as f32;
        let bottom = (rect.y + rect.h) as f32;
        let rt = &self.d2d_rt;
        let dst = D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        };
        let staged = self.card_plane
            && self.board_target_active
            && crate::card_mode() == crate::CardMode::Composed
            && self.board_surface.as_ref().is_some_and(|surface| {
                surface.stage_card(
                    entry.generation,
                    &self._d2d_factory,
                    base as u32,
                    card.height,
                    dst,
                    |surface_rt| entry.item.paint(surface_rt, card, &mut None),
                )
            });
        if !staged {
            let mut previous = Matrix3x2::default();
            rt.GetTransform(&mut previous);
            rt.SetTransform(&Matrix3x2 {
                M11: (right - left) / base as f32,
                M22: (bottom - dst.top) / card.height as f32,
                M31: left,
                M32: dst.top,
                ..Default::default()
            });
            let result = entry
                .item
                .paint(rt, card, &mut self.target_card.art.borrow_mut());
            rt.SetTransform(&previous);
            result?;
        }
        let scale = (bottom - dst.top) / card.height as f32;
        for (row, line) in entry.item.rows().iter().zip(&card.lines) {
            if row.label.is_empty() {
                continue;
            }
            let brush = match view.target_mark(&target.labels, &row.label, &row.roll) {
                Some(TargetMark::Matched) => &self.brushes.green_ring,
                Some(TargetMark::Below) => &self.brushes.gold_ring,
                Some(TargetMark::Missing) => {
                    let red = &self.target_card.missing_brush;
                    if red.get().is_none() {
                        red.set(
                            rt.CreateSolidColorBrush(
                                &D2D1_COLOR_F {
                                    r: 1.,
                                    g: 0.28,
                                    b: 0.19,
                                    a: 1.,
                                },
                                None,
                            )
                            .ok()?,
                        )
                        .ok()?;
                    }
                    red.get()?
                }
                None => continue,
            };
            let y = dst.top + line.y * scale;
            rt.FillRectangle(
                &D2D_RECT_F {
                    left: left + 28. * scale,
                    top: y + 2.,
                    right: left + 34. * scale,
                    bottom: y + line.h * scale - 2.,
                },
                brush,
            );
        }
        Some(rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn align_to_comparison_not_padded_ocr_crop() {
        let mut f = Feedback {
            bounds: [
                Some(RectI {
                    x: 1205,
                    y: 360,
                    w: 550,
                    h: 950,
                }),
                Some(RectI {
                    x: 660,
                    y: 333,
                    w: 543,
                    h: 855,
                }),
            ],
            body_edges: Some(crate::affix_card::BodyEdges {
                left: 674,
                right: 1746,
                left_top: 506,
                right_top: 506,
            }),
            ..Default::default()
        };
        let placed = target_bounds(f, 2560, 1440, 655).unwrap();
        assert_eq!((placed.w, placed.y), (536, 445));
        assert!(placed.x + placed.w <= 660);
        f.bounds.swap(0, 1);
        assert_eq!(target_bounds(f, 2560, 1440, 655).unwrap(), placed);
        let tall = target_bounds(f, 2560, 1440, 1500).unwrap();
        assert!(tall.y >= 52 && tall.y + tall.h <= 1260);
    }
    #[test]
    fn single_and_offset_pair_use_nearest_body_edge() {
        let mut f = Feedback {
            bounds: [
                Some(RectI {
                    x: 1796,
                    y: 356,
                    w: 532,
                    h: 971,
                }),
                None,
            ],
            ..Default::default()
        };
        let mut rails = crate::affix_card::BodyEdges {
            left: 1794,
            right: 2330,
            left_top: 419,
            right_top: 419,
        };
        f.body_edges = Some(rails);
        let single = target_bounds(f, 2560, 1440, 655).unwrap();
        assert_eq!(single.y + 61, 419);
        rails.left = 1254;
        rails.left_top = 265;
        f.body_edges = Some(rails);
        let pair = target_bounds(f, 2560, 1440, 655).unwrap();
        assert_eq!(pair.y + 61, 265);
        assert!(pair.x + pair.w <= 1254);
        assert_ne!(pair.x, single.x);

        f.bounds[0].as_mut().unwrap().x = 570;
        rails.left = 30;
        rails.right = 1106;
        f.body_edges = Some(rails);
        let right = target_bounds(f, 2560, 1440, 655).unwrap();
        assert!(right.x >= rails.right);
        assert_eq!(right.y + 61, 419);

        f.bounds = [Some(RectI { x: 673, y: 159, w: 228, h: 321 }), None];
        f.body_edges = Some(crate::affix_card::BodyEdges {
            left: 474, right: 894, left_top: 202, right_top: 202,
        });
        let small = target_bounds(f, 1024, 576, 984).unwrap();
        assert_eq!(small.y + (61 * small.w + 268) / 536, 202);
        assert!(small.y + small.h <= 504);
    }
    fn spec(i: usize) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
        "revision":8,"variant":2,"index":i,"grade":"legendary","art":"item-Ring",
        "rows":[{"kind":"title","icon":"","core":false,"crit":false,"seal":false,"label":"","roll":"","runs":[["","重击威能"]]}]
    })).unwrap()
    }
    #[test]
    fn native_cards_reject_stale_results_and_bound_cache() {
        let mut atlas = Atlas::default();
        assert!(atlas.read(&spec(1), (9, 2, 1)).is_none());
        assert!(atlas.read(&spec(1), (8, 2, 2)).is_none());
        let mut cache = Cache::default();
        cache.set_directory(Path::new("first"));
        for i in 0..16 {
            let key = (8, 2, i);
            cache.select(key);
            cache.card = Some(Entry::new(
                key,
                SystemTime::UNIX_EPOCH,
                atlas.read(&spec(i), key).unwrap(),
            ));
            cache.trim();
        }
        assert_eq!(cache.recent.len(), 11);
        let generation = cache
            .recent
            .iter()
            .find(|entry| entry.key.2 == 6)
            .unwrap()
            .generation;
        let (tx, rx) = mpsc::channel();
        cache.pending = Some(rx);
        assert!(cache.select((8, 2, 6)));
        assert!(tx.send(None).is_err());
        assert_eq!(cache.card.as_ref().unwrap().generation, generation);
        let key = (8, 2, 6);
        let replacement = Entry::new(
            key,
            SystemTime::UNIX_EPOCH,
            atlas.read(&spec(6), key).unwrap(),
        );
        assert_ne!(replacement.generation, generation);
        assert_eq!(cache.card.as_ref().unwrap().key, (8, 2, 6));
        cache.set_directory(Path::new("first"));
        assert_eq!(cache.card.as_ref().unwrap().generation, generation);
        assert!(cache.select((9, 2, 6)));
        assert!(cache.card.is_none() && cache.recent.is_empty());
        cache.card = Some(replacement);
        cache.set_directory(Path::new("second"));
        assert!(cache.card.is_none() && cache.key.is_none());
    }
}
