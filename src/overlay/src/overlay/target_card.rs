use super::native_item::{Atlas, Item, Layout};
use super::*;
use crate::matcher::RectI;
use crate::session::InstanceId;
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
    owner: Option<InstanceId>,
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
        Some((stamp, atlas.read_for_session(&bytes, self.key, self.owner)?))
    }
}

#[derive(Default)]
pub(super) struct Cache {
    owner: Option<InstanceId>,
    directory: Option<PathBuf>,
    key: Option<Key>,
    checked: Option<Instant>,
    stamp: Option<SystemTime>,
    pending: Option<mpsc::Receiver<ResultCard>>,
    resolved: bool,
    placement: std::cell::Cell<Option<RectI>>,
    card: Option<Entry>,
    recent: VecDeque<Entry>,
    art: std::cell::RefCell<Option<super::native_item::Art>>,
    signal: Option<Signal>,
    worker: Option<mpsc::SyncSender<Request>>,
}

impl Cache {
    fn bind(&mut self, owner: Option<InstanceId>) {
        if self.owner != owner {
            // The LRU, worker, and reply channel belong to this launch as well.
            *self = Self { owner, ..Self::default() };
        }
    }

    fn set_directory(&mut self, dir: &Path) {
        if self.directory.as_deref() != Some(dir) {
            *self = Self {
                owner: self.owner,
                directory: Some(dir.to_owned()),
                ..Self::default()
            };
        }
    }
    pub(super) fn target_changed(&mut self) {
        self.art.get_mut().take();
    }
    // Retire the decoder, replies and decoded atlas without admitting legacy
    // files when the same desktop session later enables guidance again.
    pub(super) fn release(&mut self) {
        *self = Self { owner: self.owner, ..Self::default() };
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
    // Only a verified republication of the same guide, variant and core labels
    // may keep the painted card. Never accept a pending reply from the old file.
    fn republish(&mut self, previous: u64, next: u64, variant: usize) {
        let Some(key) = self.key.as_mut() else { return };
        if previous == next || (key.0, key.1) != (previous, variant) {
            return;
        }
        key.0 = next;
        self.pending = None;
        self.checked = None;
        for entry in self.card.iter_mut().chain(&mut self.recent) {
            entry.key.0 = next;
        }
    }

    fn select(&mut self, key: Key) -> bool {
        let redraw = self.card.is_some();
        self.pending = None;
        self.resolved = false;
        self.placement.set(None);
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
            owner: self.owner,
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

// The second tooltip can finish OCR after the first native paint. Keep
// the first placement only while it still clears both measured rails.
fn stable_panel(old: Option<RectI>, next: RectI, feedback: Feedback) -> RectI {
    let Some(old) = old else { return next };
    if old.w != next.w || old.h != next.h || (old.x - next.x).abs() > next.w / 24
        || (old.y - next.y).abs() > 2 || feedback.overlaps(old)
    {
        return next;
    }
    // A small shift towards the cards can consume the reserved gap.
    if feedback.expands_right().is_some_and(|right| if right { old.x < next.x } else { old.x > next.x }) {
        return next;
    }
    old
}

pub(super) fn target_bounds(
    feedback: Feedback,
    width: i32,
    height: i32,
    card_height: u32,
) -> Option<RectI> {
    let base = super::native_item::WIDTH as i32;
    if width <= 0 || height <= 0 || card_height == 0 { return None; }
    let native = ((base * height + 720) / 1440).max(1);
    // Keep the game's expansion side, including the gap to the outer rail.
    // Below 75% of the normal UI size use the existing readable text layout.
    // The acquisition row is the final line of the card. Fit both axes
    // before painting so a tall guide cannot lose its source below the client.
    let fit_height = (i64::from(height) * i64::from(base)) / i64::from(card_height);
    let w = native.min(feedback.outer_space(width)?).min(fit_height.min(i32::MAX as i64) as i32);
    if w * 4 < native * 3 { return None; }
    let h = i32::try_from((i64::from(w) * i64::from(card_height) + i64::from(base - 1)) / i64::from(base)).ok()?;
    let (_, _, top, _) = feedback.card_edges()?;
    let align = feedback.body_edges.map_or(top, |edges| {
        // Ignore a speculative second rail above a single item's header.
        let y = if feedback.bounds.iter().flatten().count() == 1 {
            let focus = feedback.bounds.into_iter().flatten().next().unwrap();
            if (focus.x - edges.left).abs() < (focus.x + focus.w - edges.right).abs() {
                edges.left_top
            } else if (focus.x - edges.left).abs() > (focus.x + focus.w - edges.right).abs() {
                edges.right_top
            } else { edges.left_top.min(edges.right_top) }
        } else { edges.left_top.min(edges.right_top) };
        y - (super::native_item::BODY_RAIL_Y * w + base / 2) / base
    });
    feedback.beside_cards((width,height),(w,h),align)
}

impl Direct2DOverlay {
    pub(crate) fn bind_target_cards(&mut self, owner: Option<InstanceId>) {
        self.target_card.bind(owner);
    }

    // Static replay: measure the matching export with the product layout, without
    // creating an overlay window or drawing onto the input image.
    #[cfg(test)]
    pub(crate) fn replay_target_bounds(
        dir: &Path,
        key: Key,
        feedback: Feedback,
        (width, height): (i32, i32),
    ) -> Option<RectI> {
        feedback.expands_right()?;
        let bytes = fs::read(dir.join(format!("target-{}.card", key.2))).ok()?;
        let item = Atlas::default().read(&bytes, key)?;
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
        let layout = unsafe { item.layout(&factory) }?;
        target_bounds(feedback, width, height, layout.height)
    }

    // Static D2D replay. Use the actual OCR view, selection and export. The
    // layer is never presented or composited into the original game pixels.
    #[cfg(test)]
    pub(crate) fn inspect_target_paint(
        dir: &Path,
        (revision, variant, index): Key,
        build: &BuildData,
        affixes: [Option<&AffixView>; 2],
        feedback: Feedback,
        frame: &crate::paragon::Frame<'_>,
        native_panel: Option<RectI>,
        source: Option<[i32; 4]>,
    ) -> serde_json::Value {
        use windows::Win32::Graphics::Gdi::{GetObjectW, BITMAP};
        let view = affixes[0].unwrap();
        assert_eq!(view.target_index, index);
        let (width, height) = (frame.width, frame.height);
        let mut layer = Self::layer(
            width as i32, height as i32,
            build.variants.iter().map(|v| v.name.clone()).collect(),
        ).unwrap();
        layer.variant_idx = variant;
        layer.affix_details = true;
        let composed = native_panel.is_some() && std::env::var_os("D4_SLOT_COMPOSED").is_some();
        if composed {
            let selection: crate::desktop_session::Selection = serde_json::from_slice(
                &fs::read(dir.join(crate::session::SELECTION_FILE)).unwrap(),
            ).unwrap();
            assert_eq!((selection.revision, selection.variant), (revision, variant));
            layer.bind_target_cards(selection.session_id);
        }
        // A fresh layer with no export exercises the real text layout on the
        // same recognized item. Do not change the guide or touch the image.
        if native_panel.is_some() {
            let started = Instant::now();
            while !layer.card_ready() {
                assert!(started.elapsed() < Duration::from_secs(5), "missing matching export");
                layer.update_target_card(Some(dir), revision, Some(view));
                if !layer.card_ready() { std::thread::sleep(Duration::from_millis(1)); }
            }
        }
        let target = WindowTarget { hwnd: layer.hwnd, left: 0, top: 0, width, height };
        let display = crate::runtime::Display {
            affixes, feedback, ..Default::default()
        };
        if composed {
            // Exercise the actual compositor and current selection's exported
            // card on a hidden window. No game frame is changed or presented.
            layer.width = width as i32;
            layer.height = height as i32;
            let bounds = layer.composition_bounds(target, &display, true);
            assert!(bounds == target);
            layer.select_board_target(true, bounds);
            assert!(layer.board_target_active);
            layer.card_plane = true;
            layer.board_surface.as_ref().unwrap().begin_frame();
            let mut finished = false;
            assert!(!layer.draw(build, target, Some(frame.pixels), &display, &mut || {
                finished = true;
                false
            }));
            assert!(finished && !layer.window_shown);
            assert_eq!(layer.detail_panel, native_panel);
            let surface = layer.board_surface.as_ref().unwrap();
            let pixels = surface.inspect_draw().unwrap();
            let rows = affixes.map(|view| view.map(|v| {
                for (index, _, _) in &v.stats {
                    let r = v.rows[*index];
                    assert!(r.x >= 0 && r.y >= 0 && (r.x + r.w) <= width as i32 && (r.y + r.h) <= height as i32);
                    // Adjacent washes can share a boundary row. Require this
                    // stat's solid left stripe through the middle of its box.
                    let inset = (r.h / 4).max(2);
                    assert!(r.h > 2 * inset && r.w >= 2);
                    for y in r.y + inset..r.y + r.h - inset {
                        let at = 4 * (y as usize * width + (r.x + 1) as usize);
                        assert!(pixels[at + 3] > 200, "missing stat stripe at {r:?}, y={y}");
                    }
                }
                v.stats.len()
            }));
            surface.present().expect("offscreen composition failed");
            assert!(surface.card_active() && !layer.window_shown);
            eprintln!("composed gear target={index} painted stat rows={rows:?}");
            layer.select_board_target(false, target);
            layer.card_plane = false;
        }
        let mut finished = false;
        assert!(!layer.render_if(build, target, Some(frame.pixels), &display, || {
            finished = true;
            false
        }));
        assert!(finished && !layer.board_target_active);
        assert_eq!(layer.target_card.placement.get(), native_panel, "unexpected guide mode");
        let kind = if native_panel.is_some() { "card" } else { "text" };
        layer.check_status_ink(&format!("gear-{index}-{kind}"), feedback);
        let Some(panel) = layer.detail_panel else {
            assert!(native_panel.is_none(), "missing native panel");
            return serde_json::Value::Null;
        };
        if let Some(expected) = native_panel {
            assert_eq!(expected, panel);
        }
        assert!(!feedback.overlaps(panel), "layout crossed a game tooltip");

        // Isolate just this draw call from intentional strokes on the game
        // tooltip itself. This is a render-target check, not a second capture.
        let mut bitmap = BITMAP::default();
        let n = std::mem::size_of::<BITMAP>() as i32;
        let pixels = unsafe {
            let rt = &layer.d2d_rt;
            rt.BeginDraw();
            rt.Clear(None);
            let drawn = layer.draw_affix_details(view, affixes[1], feedback, build, &build.variants[variant]);
            rt.EndDraw(None, None).unwrap();
            assert_eq!(drawn, Ok(panel));
            assert_eq!(GetObjectW(layer.bitmap, n, Some(std::ptr::addr_of_mut!(bitmap).cast())), n);
            assert_eq!(bitmap.bmWidthBytes as usize, width * 4);
            assert_eq!(bitmap.bmHeight.unsigned_abs() as usize, height);
            assert!(!bitmap.bmBits.is_null());
            // The top-down DIB belongs to layer and drawing has finished.
            std::slice::from_raw_parts(bitmap.bmBits.cast::<u8>(), width * height * 4)
        };
        let (mut x0, mut y0, mut x1, mut y1) = (width as i32, height as i32, 0, 0);
        let mut ink = 0;
        for (i, px) in pixels.chunks_exact(4).enumerate() {
            if px[3] == 0 { continue; }
            let (x, y) = ((i % width) as i32, (i / width) as i32);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
            ink += 1;
        }
        assert!(ink > 0, "guide did not paint");
        let bounds = RectI { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
        assert!(!feedback.overlaps(bounds), "paint crossed a game tooltip");
        if let Some([x, y, w, h]) = source {
            assert!(x1 <= x || x0 >= x + w || y1 <= y || y0 >= y + h, "paint crossed source");
        }
        let inset = [x0 - panel.x, y0 - panel.y, panel.x + panel.w - x1, panel.y + panel.h - y1];
        assert!(inset.iter().all(|&v| v >= 0), "ink outside panel: {inset:?}");
        serde_json::json!({"ink":ink, "bounds":[x0,y0,bounds.w,bounds.h], "inset":inset,
            "layout":[panel.x,panel.y,panel.w,panel.h]})
    }

    pub(crate) fn republish_target_cards(&mut self, previous: u64, next: u64) {
        self.target_card.republish(previous, next, self.variant_idx);
    }

    pub(super) fn loading_first_card(&self, view: &AffixView) -> bool {
        let cache = &self.target_card;
        view.talisman_slot.is_none()
            && cache.key.is_some_and(|key| key.1 == self.variant_idx && key.2 == view.target_index)
            && cache.card.is_none() && cache.pending.is_some() && !cache.resolved
    }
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
            self.affix_details && v.talisman_slot.is_none()
        }) else {
            self.target_card.placement.set(None);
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
            // If the first read failed, reveal the text fallback once and
            // keep it visible during subsequent background retries.
            redraw |= !cache.resolved && cache.card.is_none();
            cache.resolved = true;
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
        if view.talisman_slot.is_some() {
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
        variant.gear_affixes.get(view.target_index)?;
        let base = super::native_item::WIDTH as i32;
        let rect = target_bounds(feedback, self.width, self.height, card.height)?;
        let rect = stable_panel(self.target_card.placement.get(), rect, feedback);
        self.target_card.placement.set(Some(rect));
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
            // The atlas surround includes shadow bleed outside the item canvas.
            // Match the bounds of the fixed-size composition surface on the DC.
            rt.PushAxisAlignedClip(&dst, windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED);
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
            rt.PopAxisAlignedClip();
            result?;
        }
        Some(rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controller_pair_fits_the_outer_gutter_without_reversing() {
        // equip01, last frame of the 297–309 interval. Layout math only.
        let feedback = Feedback {
            bounds: [
                Some(RectI { x: 1065, y: 0, w: 540, h: 1301 }),
                Some(RectI { x: 525, y: 0, w: 558, h: 963 }),
            ],
            ..Default::default()
        };
        let panel = target_bounds(feedback, 2560, 1440, 659).unwrap();
        assert_eq!((panel.x, panel.w, panel.h), (0, 513, 631));
        assert!(!feedback.overlaps(panel));
        let mut right = feedback;
        right.bounds.swap(0, 1);
        let panel = target_bounds(right, 2130, 1440, 659).unwrap();
        assert_eq!((panel.x, panel.w, panel.h), (1617, 513, 631));
        let closer = RectI { x: panel.x - 4, ..panel };
        assert_eq!(stable_panel(Some(closer), panel, right), panel);
        assert_eq!(target_bounds(right, 2019, 1440, 659).unwrap().w, 402);
        assert!(target_bounds(right, 2018, 1440, 659).is_none());
        assert!(target_bounds(right, 2000, 1440, 729).is_none());
        assert_eq!(right.details((2000,1440), (300,320)).unwrap().x, 1617);
    }

    #[test]
    fn controller_single_item_expands_away_from_the_character_panel() {
        // The character header resembles a second rail above the item.
        {
            let f = Feedback {
                opens_right: Some(false),
                bounds: [Some(RectI { x: 1068, y: 412, w: 537, h: 840 }), None],
                body_edges: Some(crate::affix_card::BodyEdges {
                    left: 1068, right: 2144, left_top: 526, right_top: 71,
                }),

                ..Default::default()
            };
            let panel = target_bounds(f, 2560, 1440, 740).unwrap();
            assert_eq!((panel.x + panel.w + 12, panel.y + 61), (1068, 526));
        }
    }

    #[test]
    fn guide_follows_the_pair_even_when_the_opposite_side_is_wider() {
        // 2560x1440 stash, column seven. Both sides fit a full-width card.
        let mut f = Feedback {
            bounds: [
                Some(RectI { x: 645, y: 0, w: 540, h: 1387 }),
                Some(RectI { x: 1185, y: 0, w: 536, h: 1316 }),
            ],
            body_edges: Some(crate::affix_card::BodyEdges {
                left: 647, right: 1721, left_top: 94, right_top: 95,
            }),

            ..Default::default()
        };
        let place = |f| target_bounds(f, 2560, 1440, 1023).unwrap();
        let right = place(f);
        assert_eq!((right.x, right.y + 61), (1733, 94));
        f.bounds.swap(0, 1);

        assert_eq!(place(f).x + right.w + 12, 645);
        f.bounds[1] = None;
        f.body_edges = None;
        f.opens_right = Some(false);

        let single = place(f);
        assert!(single.x + single.w < 1185);

        assert_eq!(place(f), single);
        let full = target_bounds(f, 2180, 1440, 900).unwrap();
        assert!(full.x + full.w < 1185 && full.w == 536);
    }

    #[test]
    fn single_card_expands_from_its_source_even_at_the_same_coordinates() {
        let mut f = Feedback {
            bounds: [Some(RectI { x: 900, y: 240, w: 540, h: 750 }), None],
            ..Default::default()
        };
        assert!(target_bounds(f, 2560, 1440, 590).is_none());
        assert!(f.details((2560, 1440), (256, 320)).is_none());
        f.opens_right = Some(false);
        assert_eq!(target_bounds(f, 2560, 1440, 590).unwrap().x, 352);
        f.opens_right = Some(true);
        for width in [2000, 2560, 3440] {
            assert_eq!(target_bounds(f, width, 1440, 590).unwrap().x, 1452);
            assert_eq!(f.details((width, 1440), (256, 320)).unwrap().x, 1452);
        }
    }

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
        assert!(placed.x + placed.w < 660);
        f.bounds.swap(0, 1);
        let reversed = target_bounds(f, 2560, 1440, 655).unwrap();
        assert!(reversed.x > 1755);
        assert_eq!(reversed.y, placed.y);
        let tall = target_bounds(f, 2560, 1440, 1500).unwrap();
        assert_eq!((tall.y + tall.h, tall.w), (1440, 514));
        assert_eq!(target_bounds(f, 2560, 1440, 1920).unwrap().h, 1440);
        assert!(target_bounds(f, 2560, 1440, 1921).is_none());
        let lifted = target_bounds(f, 2560, 1440, 1290).unwrap();
        assert_eq!((lifted.y, lifted.h), (150, 1290));
    }
    #[test]
    fn settling_pair_keeps_clear_panel_but_releases_on_overlap_or_slot_change() {
        let panel = RectI { x: 1575, y: 33, w: 536, h: 939 };
        let next = RectI { x: 1560, y: 34, ..panel };
        let mut f = Feedback::default();
        assert_eq!(stable_panel(Some(panel), next, f), panel);
        let shifted = RectI { x: 1640, ..panel };
        assert_eq!(stable_panel(Some(panel), shifted, f), shifted);
        f.bounds[1] = Some(RectI { x: 2110, ..panel });
        assert_eq!(stable_panel(Some(panel), next, f), next);
    }

    #[test]
    fn align_to_highest_confirmed_card_and_ignore_speculative_header() {
        let mut f = Feedback {
            opens_right: Some(false),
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
        f.bounds[1] = Some(RectI {x:1254, y:204, w:536, h:900});
        rails.left = 1254;
        rails.left_top = 265;
        f.body_edges = Some(rails);
        let pair = target_bounds(f, 2560, 1440, 655).unwrap();
        assert_eq!(pair.y + 61, 265);
        assert!(pair.x + pair.w <= 1254);
        assert_ne!(pair.x, single.x);

        f.bounds[0].as_mut().unwrap().x = 570;
        f.bounds[1].as_mut().unwrap().x = 30;
        rails.left = 30;
        rails.right = 1106;
        f.body_edges = Some(rails);
        assert!(target_bounds(f, 2560, 1440, 655).is_none());
        f.bounds.swap(0, 1);
        let right = target_bounds(f, 2560, 1440, 655).unwrap();
        assert!(right.x >= rails.right);
        assert_eq!(right.y + 61, 265);

        f.bounds = [Some(RectI { x: 673, y: 159, w: 228, h: 321 }), None];
        f.body_edges = Some(crate::affix_card::BodyEdges {
            left: 474, right: 894, left_top: 202, right_top: 202,
        });
        let small = target_bounds(f, 1024, 576, 984).unwrap();
        assert_eq!((small.w, small.h, small.y), (214, 393, 178));
    }
    #[test]
    #[ignore = "external stash, glowing equipped item and mythic pair screenshots"]
    fn external_native_expansion() {
        for (source, cursor, top, edge, mask) in [
            ("D4_MYTHIC_FRAME", 104, 94, 1233, (1236, 30, 543, 740)),
            ("D4_PAIR_FRAME", 1800, 317, 674, (1756, 254, 540, 735)),
            ("D4_GLOW_FRAME", 1990, 242, 1400, (834, 34, 547, 595)),
        ] {
            let mut image = image::open(std::env::var_os(source).unwrap()).unwrap().into_rgba8();
            for pixel in image.pixels_mut() { pixel.0.swap(0, 2); }
            let size = (image.width() as usize, image.height() as usize);
            // These desktop captures include the old overlay. WGC captures
            // only the game HWND. Mask the old guide, not the native cards.
            let (x, y, w, h) = mask;
            for row in y..y+h {
                image.as_mut()[4*(row*size.0+x)..4*(row*size.0+x+w)].fill(0);
            }
            if source == "D4_MYTHIC_FRAME" {
                // Move particles across the name and rarity, leaving the
                // structural rail, item power and affix values untouched.
                let mut first = None;
                for phase in 0..8 {
                    let mut animated = image.clone();
                    for dot in 0..24 {
                        let x = 185 + (dot * 37 + phase * 17) % 470;
                        let y = 113 + (dot * 31 + phase * 7) % 88;
                        for dy in 0..7 {
                            for dx in 0..7 {
                                if (dx as i32 - 3).pow(2) + (dy as i32 - 3).pow(2) <= 9 {
                                    animated.put_pixel(x + dx, y + dy, image::Rgba([249, 143, 238, 255]));
                                }
                            }
                        }
                    }
                    let cards = crate::affix_card::CardLocator::default()
                        .find_inventory(&animated, size, cursor).unwrap();
                    let bounds = [Some(cards.hovered), cards.equipped];
                    assert!(cards.equipped.unwrap().x > cards.hovered.x);
                    let body_edges = crate::affix_card::body_edges(&animated, size, bounds);
                    let f = Feedback { bounds, body_edges, ..Default::default() };
                    let panel = target_bounds(f, 2560, 1440, 590).unwrap();
                    assert_eq!(*first.get_or_insert(panel), panel);
                }
            }
            for height in [1440, 1080, 720, 900, 1152, 1600, 2160] {
                let width = height * 16 / 9;
                let scale = |n: i32| (n * height + 720) / 1440;
                let resized;
                let frame = if height == 1440 { &image } else {
                    resized = image::imageops::resize(&image, width as u32, height as u32, image::imageops::FilterType::Triangle);
                    &resized
                };
                let size = (width as usize, height as usize);
                let cards = crate::affix_card::CardLocator::default()
                    .find_inventory(frame, size, scale(cursor)).expect("missing native tooltip");
                let bounds = [Some(cards.hovered), cards.equipped];
                let body_edges = crate::affix_card::body_edges(frame, size, bounds);
                let f = Feedback { bounds, body_edges, ..Default::default() };
                let panel = target_bounds(f, width, height, 590);
                println!("{source} {height} {bounds:?} {body_edges:?} {panel:?}");
                assert_eq!(bounds[1].is_some(), source != "D4_GLOW_FRAME");
                let panel = panel.unwrap();
                assert!((panel.y + scale(61) - scale(top)).abs() <= scale(5).max(3));
                let border = if source == "D4_MYTHIC_FRAME" { panel.x - 12 } else { panel.x + panel.w + 12 };
                assert!((border - scale(edge)).abs() <= scale(28));
            }
        }
    }

    fn spec(i: usize) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
        "revision":8,"variant":2,"index":i,"grade":"legendary","art":"item-Ring",
        "rows":[{"kind":"title","icon":"","core":false,"crit":false,"seal":false,"label":"","roll":"","runs":[["","重击威能"]]}]
    })).unwrap()
    }
    #[test]
    fn managed_cards_reject_other_launches_and_drop_pending_results() {
        let previous = InstanceId(1);
        let active = InstanceId(2);
        let key = (8, 2, 1);
        let legacy = spec(1);
        let managed = |owner: InstanceId| {
            let mut value: serde_json::Value = serde_json::from_slice(&legacy).unwrap();
            value["session_id"] = serde_json::json!(owner);
            serde_json::to_vec(&value).unwrap()
        };
        let mut atlas = Atlas::default();
        assert!(atlas.read(&legacy, key).is_some());
        assert!(atlas.read(&managed(previous), key).is_some());
        let dir = std::env::temp_dir().join(format!("honghud-card-{}-{}", std::process::id(),
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("target-1.card");
        let mut cache = Cache::default();
        cache.bind(Some(active));
        cache.set_directory(&dir);
        cache.select(key);
        let old = managed(previous);
        let current = managed(active);
        for (input, accepted) in [(&legacy, false), (&old, false), (&current, true)] {
            fs::write(&file, input).unwrap();
            cache.request(key, file.clone());
            let result = cache.pending.take().unwrap().recv_timeout(Duration::from_secs(5)).unwrap();
            if accepted {
                let (stamp, item) = result.unwrap();
                cache.card = Some(Entry::new(key, stamp, item));
            } else {
                assert!(result.is_none());
            }
        }
        let (tx, rx) = mpsc::channel();
        cache.pending = Some(rx);
        cache.bind(Some(active));
        assert!(cache.card.is_some() && cache.pending.is_some());
        cache.republish(8, 9, 2);
        assert!(tx.send(None).is_err());
        assert!(cache.select((9, 2, 0)));
        assert_eq!(cache.recent.len(), 1);
        let (tx, rx) = mpsc::channel();
        cache.pending = Some(rx);
        cache.bind(Some(InstanceId(3)));
        assert!(tx.send(None).is_err());
        assert!(cache.card.is_none() && cache.key.is_none() && cache.recent.is_empty());
        cache.set_directory(&dir);
        cache.select(key);
        let (tx, rx) = mpsc::channel();
        cache.pending = Some(rx);
        cache.release();
        assert!(tx.send(None).is_err());
        assert_eq!(cache.owner, Some(InstanceId(3)));
        assert!(cache.worker.is_none() && cache.key.is_none() && cache.directory.is_none());
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn same_selection_keeps_painted_slots_and_rejects_late_files() {
        let mut atlas = Atlas::default();
        let mut cache = Cache::default();
        for i in 0..2 {
            let key = (8, 2, i);
            cache.select(key);
            cache.card = Some(Entry::new(key, SystemTime::UNIX_EPOCH, atlas.read(&spec(i), key).unwrap()));
        }
        let generations = [cache.card.as_ref().unwrap().generation, cache.recent[0].generation];
        let (tx, rx) = mpsc::channel();
        cache.pending = Some(rx);
        cache.placement.set(Some(RectI { x: 12, y: 45, w: 128, h: 256 }));
        cache.republish(7, 9, 2);
        cache.republish(8, 9, 0);
        assert_eq!(cache.key, Some((8, 2, 1)));
        cache.republish(8, 9, 2);
        assert!(tx.send(None).is_err());
        assert_eq!(cache.placement.get().unwrap().x, 12);
        assert_eq!(cache.key, Some((9, 2, 1)));
        assert_eq!(cache.card.as_ref().unwrap().generation, generations[0]);
        assert!(atlas.read(&spec(1), (9, 2, 1)).is_none());
        assert!(cache.select((9, 2, 0)));
        assert_eq!(cache.card.as_ref().unwrap().generation, generations[1]);
        assert!(cache.select((10, 2, 0)));
        assert!(cache.card.is_none() && cache.recent.is_empty());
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
