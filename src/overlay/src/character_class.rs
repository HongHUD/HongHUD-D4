mod disconnect;
mod panel;
pub(crate) use panel::PanelMatch;
#[cfg(test)]
mod replay;
mod selection;
#[cfg(test)]
pub(crate) use selection::fixtures::draw as draw_selection;
mod state;
use crate::{
    scene::Scene,
    skill_progress::identity::{BarStamp, Reader, Vote},
};
use state::{Evidence, State, INTERVAL};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) enum CharacterClass {
    Barbarian,
    Druid,
    Necromancer,
    Rogue,
    Sorcerer,
    Spiritborn,
    Paladin,
    Warlock,
}

impl CharacterClass {
    pub(crate) const ALL: [Self; 8] = [
        Self::Barbarian,
        Self::Druid,
        Self::Necromancer,
        Self::Rogue,
        Self::Sorcerer,
        Self::Spiritborn,
        Self::Paladin,
        Self::Warlock,
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Barbarian => "Barbarian",
            Self::Druid => "Druid",
            Self::Necromancer => "Necromancer",
            Self::Rogue => "Rogue",
            Self::Sorcerer => "Sorcerer",
            Self::Spiritborn => "Spiritborn",
            Self::Paladin => "Paladin",
            Self::Warlock => "Warlock",
        }
    }
}

/// A change here only schedules a real read. Keep the last *read* as the
/// reference so a gradual change cannot hide behind small per-frame deltas.
struct Watch {
    size: (usize, usize),
    layout: Option<CharacterClass>,
    emblem: Option<[[u8; 64]; 2]>,
    bar: BarStamp,
    checked: Instant,
}

impl Watch {
    fn capture(frame: ClassFrame<'_>, layout: Option<CharacterClass>, now: Instant) -> Self {
        Self {
            size: (frame.width, frame.height),
            layout,
            emblem: frame.emblem_stamp(),
            // With a GPU result the exact vote is already available. Never
            // use a second, sparse CPU sampling of the bar to veto that vote.
            bar: if frame.gpu.is_some() {
                BarStamp::default()
            } else {
                Reader::stamp(frame.pixels, frame.width, frame.height,
                    crate::capture::locate_bar(frame.pixels, frame.width, frame.height))
            },
            checked: now,
        }
    }

    fn changed(&self, old: &Self) -> bool {
        self.size != old.size
            || self.layout != old.layout
            || self.emblem != old.emblem
            || self.bar.changed(&old.bar)
            // Defer tiny changes such as a counter flicker. Recheck sustained
            // differences near the matcher's threshold, never a still bar.
            || (self.bar != old.bar && self.checked.saturating_duration_since(old.checked) >= Duration::from_secs(1))
    }
}

#[derive(Clone, Copy, serde::Serialize)]
pub(crate) struct ClassStatus {
    pub(crate) class: Option<&'static str>,
    state: &'static str,
    candidate: Option<&'static str>,
    remembered: Option<&'static str>,
    event: &'static str,
}

#[derive(Default)]
pub(crate) struct ClassTracker {
    state: State,
    actions: Reader,
    panel: panel::PanelReader,
    equipment_visible: bool,
    class_page: Option<CharacterClass>,
    next_sample: Option<Instant>,
    watch: Option<Watch>,
    paused_canvas: Option<panel::PausedCanvas>,
    conflicting_frame: bool,
    last_event: Option<&'static str>,
}

impl ClassTracker {
    pub(crate) fn status(&self) -> ClassStatus {
        ClassStatus {
            class: self.trusted().map(CharacterClass::id),
            state: self.state.name(),
            candidate: self.state.candidate().map(CharacterClass::id),
            remembered: self.state.remembered().map(CharacterClass::id),
            event: self.last_event.unwrap_or("initial"),
        }
    }

    pub(crate) fn remember_canvas(&mut self, frame: &crate::paragon::Frame<'_>, scene: Scene) {
        // Only on interruption: never copy a whole frame or keep checking the
        // canvas while the player is dragging an already identified board.
        self.paused_canvas = match self.state {
            State::Locked(_) => panel::PausedCanvas::capture(frame, scene),
            _ => None,
        };
    }

    fn resume_canvas(
        &mut self,
        frame: &crate::paragon::Frame<'_>,
        observed: Scene,
    ) -> Option<CharacterClass> {
        // Compare only the very first fresh frame. Later opening an unrelated
        // board cannot reactivate a character remembered before the break.
        if let (Some(old), State::Rechecking(hero, None)) = (self.paused_canvas.take(), self.state)
        {
            if old.resumes(frame, observed) {
                self.state = State::Locked(hero);
                return Some(hero);
            }
        }
        None
    }

    pub(crate) fn interrupt_sampling(&mut self) {
        self.panel.clear();
        self.state.interrupt();
        self.watch = None;
        self.next_sample = None;
        self.equipment_visible = false;
        self.class_page = None;
        self.conflicting_frame = false;
        self.last_event = Some("interrupted");
    }

    pub(crate) fn observe_input(
        &mut self,
        input: &crate::capture::FrameInput<'_>,
        scenes: &crate::scene::SceneTracker,
        fresh: bool,
        visible: bool,
        now: Instant,
    ) {
        match input {
            crate::capture::FrameInput::Client(client) => self.observe(client, scenes, fresh, visible, now),
            _ if fresh => self.end_character(),
            _ => {}
        }
    }

    /// Called only for a usable surface. A cached frame may receive an
    /// independently solved skill tree, but cannot advance a two-frame vote.
    pub(crate) fn observe(
        &mut self,
        source: &impl crate::capture::FrameSource,
        scenes: &crate::scene::SceneTracker,
        fresh: bool,
        visible: bool,
        now: Instant,
    ) {
        let frame = source.frame();
        if fresh {
            let _probe = crate::telemetry::span("class_probe");
            if scenes.observed().ends_character() {
                self.end_character();
                return;
            }
            if scenes.exit_check_only() {
                self.paused_canvas = None;
                self.interrupt_sampling();
                return;
            }
            if let Some(mut class) = ClassFrame::new(frame.pixels, frame.width, frame.height) {
                class.gpu = scenes.gpu;
                let resumed = self.resume_canvas(frame, scenes.observed());
                // Suppress direct votes even on the first board frame, before
                // the scene is stable. A confirmed class still checks conflicts.
                let scene = match scenes.observed() {
                    board @ Scene::Paragon(_) => board,
                    _ => scenes.actionable(),
                };
                self.observe_scene(class, now, scene);
                // Direct evidence on this frame can still veto the resume.
                if resumed.is_some() && resumed == self.trusted() {
                    self.last_event = Some("same_canvas");
                }
            } else {
                self.paused_canvas = None;
                self.interrupt_sampling();
                return;
            }
        }
        if visible {
            self.observe_panel(source, scenes.actionable(), fresh, now, scenes.gpu);
        } else {
            self.panel.clear();
        }
    }

    fn observe_panel(
        &mut self,
        source: &impl crate::capture::FrameSource,
        scene: Scene,
        fresh: bool,
        now: Instant,
        gpu: Option<crate::capture::Evidence>,
    ) {
        // An answer submitted before an icon vote or a conflict must never
        // overwrite that newer evidence, even if the canvas hasn't moved.
        if matches!(self.state, State::Locked(_))
            || self.conflicting_frame
            || self.state.candidate().is_some()
        {
            self.panel.clear();
        } else if let Some(hero) = self.panel.observe(source, scene, fresh) {
            let frame = source.frame();
            // The action bar may have appeared between scheduled probes or
            // outside the canvas. A cached frame can veto but never add a vote.
            if let Some(mut current) = ClassFrame::new(frame.pixels, frame.width, frame.height) {
                current.gpu = gpu;
                self.accept_panel(current, hero, now);
            }
            self.panel.clear();
        }
    }

    fn accept_panel(&mut self, frame: ClassFrame<'_>, hero: CharacterClass, now: Instant) {
        let actions = frame.gpu.map_or_else(|| self.actions.read(frame.pixels, frame.width, frame.height), |gpu| gpu.vote);
        let layout = frame.equipment_class();
        let evidence = Self::combine(actions, frame.class_tab(), layout, Some(hero));
        self.conflicting_frame = evidence == Evidence::Conflict;
        self.last_event = Some(if self.conflicting_frame {
            "conflict"
        } else {
            "panel"
        });
        self.state.observe(evidence, now);
        self.watch = (!self.conflicting_frame).then(|| Watch::capture(frame, layout, now));
    }

    pub(crate) fn background_class(&self) -> Option<CharacterClass> {
        self.state.remembered().filter(|_| !self.disputed())
    }

    #[cfg(test)]
    pub(crate) fn confirmed(&self) -> Option<CharacterClass> {
        self.state.remembered()
    }

    pub(crate) fn trusted(&self) -> Option<CharacterClass> {
        self.state.trusted()
    }

    fn disputed(&self) -> bool {
        matches!(self.state, State::Disputed(..))
    }

    pub(crate) fn suspended(&self) -> bool {
        self.disputed() || matches!(self.state, State::Rechecking(..))
    }

    // A fresh GPU result can veto a previous decision even when the next
    // periodic read is not due. Do not count an early repeat as a new vote.
    fn needs_review(&self, vote: Option<Vote>) -> bool {
        // A conflict describes one observation. Recheck the next fresh one
        // even if WGC stops afterwards. Missing evidence cannot clear a dispute.
        if self.conflicting_frame {
            return true;
        }
        match vote {
            Some(Vote::Conflict) => true,
            Some(Vote::Skill(hero)) => self.state.candidate().or(self.trusted()) != Some(hero),
            None | Some(Vote::NoIcon) => false,
        }
    }

    pub(crate) fn confirmation_delay(&self, now: Instant) -> Option<Duration> {
        self.state
            .confirmation_due()
            .filter(|due| *due > now)
            .map(|due| due - now)
    }

    #[cfg(test)]
    pub(crate) fn update(&mut self, frame: ClassFrame<'_>, now: Instant, reset_character: bool) {
        self.observe_scene(
            frame,
            now,
            if reset_character {
                Scene::Disconnected
            } else {
                Scene::Idle
            },
        );
    }

    fn end_character(&mut self) {
        *self = Self::default();
        self.last_event = Some("character_exit");
    }

    /// Called only for a fresh, size-matched frame. The return value records
    /// whether we actually ran the template matchers on this frame.
    pub(crate) fn observe_scene(
        &mut self,
        frame: ClassFrame<'_>,
        now: Instant,
        scene: Scene,
    ) -> bool {
        if scene.ends_character() {
            self.end_character();
            return false;
        }
        let board = matches!(scene, Scene::Paragon(_));
        if board && self.trusted().is_none() {
            self.interrupt_sampling();
            self.last_event = Some("waiting_paragon_class");
            return false;
        }
        let page = crate::expertise::confirmed(None, scene);
        let equipment = frame.weapon_panel();
        let urgent = self.needs_review(frame.gpu.map(|gpu| gpu.vote));
        let opened =
            (equipment && !self.equipment_visible) || (page.is_some() && page != self.class_page);
        self.equipment_visible = equipment;
        self.class_page = page;
        let due = self.next_sample.is_none_or(|next| now >= next);
        if !due && !opened && !urgent {
            self.last_event = Some("waiting");
            return false;
        }
        if due {
            self.next_sample = Some(now + INTERVAL);
        }
        self.state.expire(now);
        let layout = equipment.then(|| frame.weapon_layout()).flatten();
        let signals =
            matches!(self.state, State::Locked(_)).then(|| Watch::capture(frame, layout, now));
        if !opened && !urgent
            && signals
                .as_ref()
                .zip(self.watch.as_ref())
                .is_some_and(|(new, old)| !new.changed(old))
        {
            self.last_event = Some("unchanged");
            return false;
        }

        let actions = frame.gpu.map_or_else(|| self.actions.read(frame.pixels, frame.width, frame.height), |gpu| gpu.vote);
        // A generic mechanic page was identified from this exact emblem.
        let emblem = if matches!(scene, Scene::Mechanic(_)) {
            None
        } else {
            frame.class_tab()
        };
        let evidence = Self::combine(actions, emblem, layout, page);
        let evidence = if board { self.state.board_veto(evidence) } else { evidence };
        self.conflicting_frame = evidence == Evidence::Conflict;
        self.last_event = Some(match evidence {
            Evidence::Conflict => "conflict",
            Evidence::Unique(_) if page.is_some() => "class_page",
            Evidence::Unique(_) => "weapon_layout",
            Evidence::Icon(_) => "icon",
            Evidence::Missing => "missing",
        });
        self.state.observe(evidence, now);
        if let Some(delay) = self.confirmation_delay(now) {
            self.next_sample = Some(now + delay);
        }
        self.watch = matches!(self.state, State::Locked(_))
            .then(|| signals.unwrap_or_else(|| Watch::capture(frame, layout, now)));
        true
    }

    fn combine(
        actions: Vote,
        emblem: Option<CharacterClass>,
        layout: Option<CharacterClass>,
        page: Option<CharacterClass>,
    ) -> Evidence {
        let mut hero = match actions {
            Vote::NoIcon => None,
            Vote::Skill(c) => Some(c),
            Vote::Conflict => return Evidence::Conflict,
        };
        for c in [emblem, layout, page].into_iter().flatten() {
            if hero.is_some_and(|before| before != c) {
                return Evidence::Conflict;
            }
            hero = Some(c);
        }
        match hero {
            Some(c) if layout.is_some() || page.is_some() => Evidence::Unique(c),
            Some(c) => Evidence::Icon(c),
            None => Evidence::Missing,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ClassFrame<'a> {
    pub(crate) gpu: Option<crate::capture::Evidence>,
    pixels: &'a [u8],
    width: usize,
    height: usize,
    scale: f32,
}

impl<'a> ClassFrame<'a> {
    pub(crate) fn new(pixels: &'a [u8], width: usize, height: usize) -> Option<Self> {
        if width < 320 || height < 240 || width.checked_mul(height).and_then(|n|n.checked_mul(4)) != Some(pixels.len()) {
            return None;
        }
        Some(Self {
            pixels,
            width,
            height,
            gpu: None,
            scale: height as f32 / 1152.0,
        })
    }

    pub(crate) fn gpu_templates(width: usize, height: usize) -> Vec<u32> {
        // Only geometry is needed to resample the native art.
        let layout = Self { pixels: &[], width, height, scale: height as f32 / 1152., gpu: None };
        let mut words = vec![0; 544];
        selection::templates(layout, &mut words);
        disconnect::templates(layout, &mut words);
        words
    }

    fn rgb(self, x: f32, y: f32) -> [i16; 3] {
        let x = (x * self.scale).round() as i32;
        let y = (y * self.scale).round() as i32;
        if x < 0 || x as usize >= self.width || y < 0 || y as usize >= self.height {
            return [0; 3];
        }
        let i = (y as usize * self.width + x as usize) * 4;
        [
            self.pixels[i + 2].into(),
            self.pixels[i + 1].into(),
            self.pixels[i].into(),
        ]
    }

    fn luma(self, x: f32, y: f32) -> i16 {
        let [r, g, b] = self.rgb(x, y);
        (3 * r + 6 * g + b) / 10
    }

    pub(crate) fn activity_panel_visible(self) -> bool {
        // The left activity panel has a pale title strip between dark rails and a
        // dark diamond at each end. Sample clear of the localized title.
        let strip = [128.0, 200.0, 264.0, 484.0, 568.0, 628.0]
            .into_iter()
            .filter(|&x| {
                let center = self.luma(x, 106.0);
                center >= 105 && center - self.luma(x, 72.0).max(self.luma(x, 142.0)) >= 60
            })
            .count();
        // Both ornaments shift together with the width of the title strip.
        strip >= 5 && [(77.0, 106.0), (67.0, 110.0)].into_iter().any(|(left, y)| {
            [left, 750.0 - left].into_iter().all(|x| {
                self.luma(x, y - 13.0).min(self.luma(x, y + 13.0)) - self.luma(x, y) >= 40
            })
        })
    }

    fn panel(self) -> crate::paragon::Frame<'a> {
        crate::paragon::Frame {
            pixels: self.pixels,
            width: self.width,
            height: self.height,
        }
    }

    pub(crate) fn prompts(self) -> crate::capture::prompts::Prompts {
        self.gpu.map(|g| g.prompts).unwrap_or_default()
    }

    // When GPU evidence is available, never turn a single visible shoulder
    // into an unshifted emblem. Closing X is independent keyboard evidence.
    fn emblem_anchors(self) -> Option<[f32; 2]> {
        use crate::capture::prompts::Strip;
        // MainInGameMenu (142317) uses 65-wide items and -2 spacing in
        // 1200-high units. A seasonal tab can be present at the right end.
        const PITCH: f32 = (65. - 2.) * 1440. / 1200.;
        match self.prompts().nav {
            nav @ Strip::Xbox(_) => {
                let inset =
                    (self.width as f32 - nav.first_icon(self.height)?) * 1440. / self.height as f32;
                // The shoulder already includes the current number of tabs.
                Some([(2560. - inset + PITCH).round(); 2])
            }
            Strip::Uncertain => None,
            Strip::Absent
                if self.gpu.is_none() && crate::ui_layout::shoulder_tabs(&self.panel()) =>
            {
                Some([2293. - 55.; 2])
            }
            Strip::Absent => {
                // A hover label may cover the close button. Require the
                // actual equipment controls or paired skill tabs in its place.
                let panel = self.character_panel_visible()
                    || (self.has_bag_art() && self.equipment_tab_selected())
                    || matches!(self.panel().tree_tab_at(false, self.prompts().tree),
                        Some(crate::paragon::CharacterTab::Skills(_)));
                panel.then_some([2293., 2293. - PITCH])
            }
        }
    }

    pub(crate) fn bag(self) -> Option<crate::ui_layout::BagTabs> {
        self.gpu.map_or_else(|| crate::ui_layout::BagTabs::locate(&self.panel()), |g| g.bag)
    }

    pub(crate) fn bag_scores(self) -> [Option<f32>; 5] {
        self.bag().map_or([None; 5], |tabs| tabs.scores)
    }

    pub(crate) fn has_bag_art(self) -> bool {
        self.bag().is_some()
    }

    pub(crate) fn socketables_visible(self) -> bool {
        use crate::capture::prompts::Strip;
        let Some(tabs) = self.bag() else { return false };
        // The dim, inactive pane in a two-panel view can still show the
        // selected category. Require its diamond as well as both red rails.
        if tabs.selected != Some(3) || self.prompts().bag == Strip::Uncertain
            || (self.prompts().vendor != Strip::Absent && self.controller_card_source_left() != Some(false))
        {
            return false;
        }
        let cx = self.width as f32 / self.scale - (215. + tabs.shift) * 0.8;
        [-3., 0., 3.].into_iter().any(|dx| self.luma(cx + dx, 741.) >= 115)
    }

    // On a dim panel the curved red rim can fall below the usual threshold.
    // Require both arms of the X to contrast with the red plate in all four
    // quadrants. Only use this after independent panel classification.
    pub(crate) fn mouse_close_visible(self) -> bool {
        if self.character_panel_visible() {
            return true;
        }
        let center = self.width as f32 / self.scale - 21.;
        // Standalone panels and the shared menu have different side insets.
        [0., -1., 1., -2., 2., -3., 3.].into_iter()
            .any(|dx| self.close_cross(center + dx, 80.))
    }

    fn close_cross(self, cx: f32, cy: f32) -> bool {
        let at = |x, y| self.rgb(cx + x, cy + y);
        let backdrop = [(-6., 0.), (6., 0.), (0., -6.), (0., 6.)].map(|(x, y)| at(x, y));
        let red_plate = backdrop.iter().filter(|&&[r, g, b]| {
            let red = r - g.max(b);
            red >= 8 && red * 3 >= r
        }).count();
        if red_plate < 3 {
            return false;
        }
        let green = backdrop.iter().map(|p| p[1]).sum::<i16>() / 4;
        let [r, g, b] = at(0., 0.);
        let contrast = g - green;
        if contrast < 25 || r < g || b <= green {
            return false;
        }
        let cross = [-1., 1.].into_iter().all(|dx| {
            [-1., 1.].into_iter().all(|dy| {
                [3., 4., 5., 6.].into_iter().filter(|&d| {
                    let [r, g, b] = at(dx * d, dy * d);
                    (g - green) * 2 >= contrast && r >= g && (b - green) * 3 >= contrast
                }).count() >= 3
            })
        });
        cross && (contrast >= 55 || self.title_keycap())
    }

    // Pale key with an inked interior and four darker edges. Search for the
    // actual rim, since the scenery immediately outside can itself be bright.
    // All offsets in this probe are 1200-high UI units, not key codes.
    fn keycap(self, cx: f32, cy: f32) -> bool {
        let unit = 1152. / 1200.;
        let at = |x: f32, y: f32| self.rgb((cx + x) * unit, (cy + y) * unit);
        let edge = |x, y| {
            let [r, g, b] = at(x, y);
            g >= 95 && (r - g).abs() <= 30 && (b - g).abs() <= 36
                && [1.2, 1.35, 1.5, 1.7].into_iter().any(|k| g - at(x * k, y * k)[1] >= 45)
        };
        if ![-1., 1.].into_iter().all(|side| {
            [-4., 0., 4.].into_iter().filter(|&v| {
                edge(side * 7., v) && edge(v, side * 7.5)
            }).count() >= 2
        }) {
            return false;
        }
        let level = at(0., -7.5)[1];
        let ink = (-2..=2).flat_map(|j| (-2..=2).map(move |i| (i, j)))
            .filter(|&(x, y)| level - at(2. * x as f32, 2. * y as f32)[1] >= 45)
            .count();
        (3..=18).contains(&ink)
    }

    pub(crate) fn title_keycap(self) -> bool {
        // MenuTitle_Prompt follows the localized title in a 280-unit container.
        let right = self.width as f32 * 1200. / self.height as f32;
        (400..=680).step_by(2).any(|inset| {
            [29., 31., 33.].into_iter().any(|cy| self.keycap(right - inset as f32, cy))
        })
    }

    // A hover label can hide the close button. Check the sidebar's own
    // Legend/KBM_Stack button rails and corroborate with ActionBar keycaps.
    // Neither the HUD nor the legend alone can identify the active panel.
    pub(crate) fn tree_mouse_controls(self) -> bool {
        let Some(bar) = self.gpu.and_then(|g| g.bar_pose) else { return false };
        if bar.client != [self.width, self.height] { return false; }
        let unit = 1152. / 1200.;
        let mid = self.width as f32 / self.scale - 384. * unit;
        // The centered legend may show one or two buttons (min width 150).
        let red = |dx: f32, bottom: f32| {
            let [r, g, b] = self.rgb(mid + dx * unit, 1152. - bottom * unit);
            r - g.max(b) >= 32
        };
        let button = (-14..=14).filter(|&i| {
            let x = i as f32 * 4.;
            [15., 45.].into_iter().all(|y| [-2., 0., 2.].into_iter().any(|d| red(x, y + d)))
                && !red(x, 6.) && !red(x, 55.)
        }).count() >= 20;
        let s = 1200. / self.height as f32;
        button && bar.slot_bounds[..4].iter().flatten().filter(|&&[x, y, w, h]| {
            let cx = (x as f32 + w as f32 * 0.5) * s;
            let cy = (y + h) as f32 * s + 19.;
            (-2..=2).any(|dy| (-2..=2).any(|dx| self.keycap(cx + dx as f32, cy + dy as f32)))
        }).count() >= 3
    }

    pub(crate) fn mouse_bag_visible(self) -> bool {
        self.bag().is_some_and(|tabs| tabs.mouse_layout())
    }

    pub(crate) fn equipment_tab_selected(self) -> bool {
        self.panel().equipment_tab(self.prompts().nav).is_some()
    }

    pub(crate) fn controller_card_source_left(self) -> Option<bool> {
        use crate::capture::prompts::Strip;
        let prompts = self.prompts();
        // Both panes contain items. The presence of the bag does not
        // identify the source of a crafting or stash tooltip.
        if prompts.vendor != Strip::Absent {
            return self.panel().controller_source_left(prompts.vendor);
        }
        (matches!(prompts.nav, Strip::Xbox(_)) && self.equipment_visible()).then_some(false)
    }

    // The runtime already masks the Xbox pointer. A controller source is
    // only an ordering hint for the rail search, never a hovered bag cell.
    pub(crate) fn equipment_pointer(self, cursor: (i32, i32)) -> (i32, i32) {
        if self.gpu.is_some() {
            if cursor.0 >= 0 { return cursor; }
            return match self.controller_card_source_left() {
                Some(true) => (0, -1),
                Some(false) => (self.width as i32 - 1, -1),
                None => (-1, -1),
            };
        }
        // Legacy CPU-only callers have no strip evidence.
        if self.bag().is_some_and(|t| t.selected == Some(1) && !t.mouse_layout())
            && self.equipment_visible()
        {
            (self.width as i32 - (711.0 * self.scale).round() as i32, -1)
        } else {
            cursor
        }
    }

    pub(crate) fn equipment_visible(self) -> bool {
        // The bag header and its red sort circle are below the paper doll.
        // Their locations are shared by both character-tab arrangements.
        let right = self.width as f32 / self.scale;
        let red = |x, y| {
            let [r, g, b] = self.rgb(x, y);
            r >= 93 && r - g >= 38 && r - b >= 45
        };
        let red_sort = [741.0, 746.0, 751.0]
            .into_iter()
            .flat_map(|y| [-10.0, -6.0, 0.0, 6.0, 10.0].map(|x| (x, y)))
            .filter(|&(x, y)| red(right - 711.0 + x, y))
            .count();
        let tab_is_red = if self.gpu.is_some() {
            self.equipment_tab_selected()
        } else {
            [214.0, 274.0, 320.0].into_iter().any(|x| {
                [21.0, 26.0, 31.0]
                    .into_iter()
                    .filter(|&y| red(right - x - 14.0, y) && red(right - x + 14.0, y))
                    .count()
                    >= 2
            })
        };
        // A comparison may cover the sort control. The active gear category
        // is independent of the top strip and of the current focus rectangle.
        let category = self.bag().is_some_and(|tabs| tabs.selected == Some(1));
        (red_sort >= 6 || category) && tab_is_red
    }

    /// The stash has no character tabs. When a comparison covers the chest
    /// header, the bag's sort button and selected category remain visible.
    pub(crate) fn stash_visible(self) -> bool {
        let right = self.width as f32 / self.scale;
        let red = |x, y| {
            let [r, g, b] = self.rgb(x, y);
            r >= 54 && r - g > 38 && r - b > 38
        };
        let red_edges = |x: f32, y: f32, spread: f32| {
            [-6.0, 0.0, 6.0].into_iter()
                .filter(|dy| red(x - spread, y + dy) && red(x + spread, y + dy))
                .count() >= 2
        };
        let gear = self.bag().filter(|tabs| tabs.selected == Some(1));
        let bag = red_edges(right - 715.0, 739.0, 10.0) && gear.is_some();
        let chest = red_edges(90.0, 253.0, 10.0)
            && (0..7).any(|i| red_edges(175.0 + 66.0 * i as f32, 181.0, 23.0));
        // Controller stash replaces the sort circle with a top-center LB/RB
        // Withdraw/Deposit bar while keeping the right-side bag category icon
        // visible (dimmed when browsing the chest).
        let mid = right / 2.0;
        let controller_top = [-54.0, 54.0].into_iter().any(|offset| {
            [18.0, 22.0, 26.0]
                .into_iter()
                .filter(|&y| red(mid + offset - 24.0, y) && red(mid + offset + 24.0, y))
                .count()
                >= 2
        });
        let controller_bag = gear.is_some_and(|tabs| !tabs.mouse_layout());
        bag || chest || (controller_top && controller_bag)
    }

    // Look for straight frame edges, including on empty or dimmed slots.
    fn slot_rim(self, inset: f32, top: f32, bottom: f32, contrast: i16, coherent: bool) -> bool {
        let center = self.width as f32 / self.scale - inset;
        let rail = |y| {
            (-4..=4).any(|dy| {
                let y = y + dy as f32;
                let mut rising = 0;
                let mut falling = 0;
                for n in -5..=5 {
                    let x = center + n as f32 * 4.0;
                    let delta = self.luma(x, y + 2.0) - self.luma(x, y - 2.0);
                    rising += usize::from(delta >= contrast);
                    falling += usize::from(delta <= -contrast);
                }
                if coherent { rising.max(falling) >= 9 } else { rising + falling >= 9 }
            })
        };
        rail(top) && rail(bottom)
    }

    pub(crate) fn gear_column_visible(self) -> bool {
        // Coordinates are in 1152-high layout units, anchored to the right edge.
        // The weapon frame is larger and separated from the five armor slots.
        let armor = [(83., 178.), (184., 279.), (285., 380.), (386., 481.),
                     (487., 582.), (590., 699.)];
        let jewelry = [(191., 284.), (292., 385.), (393., 486.)];
        let column = |inset: f32, slots: &[(f32, f32)]| {
            [0., -8., 8.].into_iter().any(|dx|
                slots.iter().all(|&(top, bottom)| self.slot_rim(inset + dx, top, bottom, 5, true)))
        };
        let rings = column(65., &jewelry);
        if !self.gpu.is_some_and(|g| g.hud.is_some()) {
            return rings || column(451., &armor);
        }
        // Floor tiles can line up with an entire dim column. If the full HUD
        // is present, require a second column or an independent panel control.
        // A corner HUD or a wide client can leave the HUD visible behind a bag.
        let gear = column(451., &armor);
        if rings == gear {
            return rings;
        }
        self.character_panel_visible() || self.has_bag_art()
            || self.prompts().nav.center().is_some()
            || (self.gpu.is_none() && crate::ui_layout::shoulder_tabs(&self.panel()))
    }

    fn weapon_panel(self) -> bool {
        // Stash and vendor layouts can omit the character tab. In that case
        // insist on independent inventory art AND the equipment column.
        self.equipment_visible() || (self.has_bag_art() && self.gear_column_visible())
    }

    pub(crate) fn equipment_class(self) -> Option<CharacterClass> {
        self.weapon_panel().then(|| self.weapon_layout()).flatten()
    }

    // Only sample after confirming the equipment controls.
    fn weapon_layout(self) -> Option<CharacterClass> {
        let slot = |inset, top, bottom| self.slot_rim(inset, top, bottom, 11, false);
        // CharacterPanel 157080, paperdoll_arsenal vs paperdoll_arsenal_rogue.
        // Only the former has two large outer slots. The latter has a small
        // pair on the right. Never let a coincident rim break a tie by order.
        if !slot(451., 590., 699.) {
            return None;
        }
        let pair = |a, b| slot(a, 595., 689.) && slot(b, 595., 689.);
        Self::unique_weapons(pair(298., 230.) && slot(68., 590., 699.), pair(134., 68.))
    }

    fn unique_weapons(arsenal: bool, ranged: bool) -> Option<CharacterClass> {
        match (arsenal, ranged) {
            (true, false) => Some(CharacterClass::Barbarian),
            (false, true) => Some(CharacterClass::Rogue),
            _ => None,
        }
    }

    pub(crate) fn emblem_reading(self) -> Option<crate::scene_symbols::Emblem> {
        let anchors = self.emblem_anchors()?;
        let count = if anchors[0] == anchors[1] { 1 } else { 2 };
        crate::scene_symbols::emblem_at(&self.panel(), &anchors[..count])
    }

    pub(crate) fn class_tab(self) -> Option<CharacterClass> {
        self.emblem_reading()?.accepted()
    }

    fn emblem_stamp(self) -> Option<[[u8; 64]; 2]> {
        let frame = self.panel();
        Some(self.emblem_anchors()?.map(|x| std::array::from_fn(|i| {
            crate::ui_layout::Anchor::Right.sample(
                &frame, x.round() as usize + i % 8 * 5 - 18, 22 + i / 8 * 5,
            )[1]
        })))
    }

    pub(crate) fn selected_mechanic(self) -> Option<CharacterClass> {
        let frame = self.panel();
        let factor = self.height as f32 / 1440.;
        let pitch = 63. * self.height as f32 / 1200.;
        let selected = |x: f32| {
            let red = |x| frame.tab_red(x, 40. * factor);
            let active = red(x);
            // Use the same strip contrast as the equipment page. Check the
            // two neighbours to exclude a selected helmet or abilities tab.
            active >= 35. && active - red(x - pitch).max(red(x + pitch)) >= 27.
        };
        if !self.emblem_anchors()?.into_iter().any(|x| selected(self.width as f32 - (2560. - x) * factor)) {
            return None;
        }
        let reading = self.emblem_reading()?;
        selected(reading.center[0]).then_some(reading.accepted()?)
    }

    pub(crate) fn character_panel_visible(self) -> bool {
        // On wider windows the right-side panel can leave both globes visible.
        // Its red close button has a bright cross between the two red edges.
        let x = self.width as f32 / self.scale - 21.0;
        // Pixel rounding can move the outer samples off the curved rim.
        // Count each band once, even when both nearby rows match.
        let rows = [[70.0, 72.0], [74.0, 74.0], [90.0, 88.0]];
        let [r, g, b] = self.rgb(x, 80.0);
        r >= 130
            && g >= 115
            && b >= 95
            && rows
                .into_iter()
                .filter(|band| {
                    band.iter().any(|&y| [-10.0, 10.0].into_iter().all(|dx| {
                        let [r, g, b] = self.rgb(x + dx, y);
                        r >= 85 && r - g >= 35 && r - b >= 35
                    }))
                })
                .count()
                >= 2
    }


}

#[cfg(test)]
mod tests {
    use super::*;
    use CharacterClass::*;

    fn paint(frame: &mut [u8], x: usize, y: usize, [r, g, b]: [u8; 3]) {
        let i = (y * 2048 + x) * 4;
        frame[i..i + 4].copy_from_slice(&[b, g, r, 255]);
    }

    fn hud_with_orb(rgb: [u8; 3]) -> Vec<u8> {
        let mut frame = vec![0; 2048 * 1152 * 4];
        for x in 840..=1210 {
            paint(&mut frame, x, 1027, [85; 3]);
        }
        paint(&mut frame, 649, 1057, [150, 25, 25]);
        for y in 977..=1137 {
            for x in 1316..=1476 {
                let radius_sq = (x as i32 - 1396).pow(2) + (y as i32 - 1057).pow(2);
                if radius_sq <= 82 * 82 {
                    paint(&mut frame, x, y, if radius_sq <= 70 * 70 { rgb } else { [40, 53, 62] });
                }
            }
        }
        frame
    }

    fn check_sequence(frames: &[(u64, &[u8], Option<CharacterClass>)]) {
        let start = Instant::now();
        let mut tracker = ClassTracker::default();
        for &(ms, pixels, expected) in frames {
            let frame = ClassFrame::new(pixels, 2048, 1152).unwrap();
            tracker.update(frame, start + Duration::from_millis(ms), frame.character_selection());
            assert_eq!(tracker.trusted(), expected, "at {ms} ms");
        }
    }

    #[test]
    fn focus_loss_preserves_class_but_discards_unconfirmed_votes() {
        use crate::{update_foreground, WindowTarget};
        let pixels = vec![0; 2048 * 1152 * 4];
        let target = WindowTarget { hwnd: Default::default(), left: 0, top: 0, width: 2048, height: 1152 };
        let mut active = None;
        let mut class = ClassTracker::default();
        assert!(update_foreground(&mut active, Some(target)));
        let frame = ClassFrame::new(&pixels, target.width, target.height).unwrap();
        let now = Instant::now();
        class.state.observe(Evidence::Unique(Barbarian), now);
        let moved = WindowTarget { left: -2048, ..target };
        assert!(!update_foreground(&mut active, Some(moved)));
        assert_eq!(class.confirmed(), Some(Barbarian));
        class.interrupt_sampling();
        class.state.observe(Evidence::Icon(Barbarian), now);
        for surface in [None, Some(target)] {
            assert!(update_foreground(&mut active, surface));
            class.interrupt_sampling();
            assert_eq!(class.confirmed(), Some(Barbarian));
        }
        class.update(frame, now + Duration::from_millis(420), false);
        class.state.observe(Evidence::Icon(Barbarian), now + Duration::from_millis(540));
        assert_eq!(class.trusted(), None);
        class.state.observe(Evidence::Icon(Barbarian), now + Duration::from_millis(660));
        assert_eq!(class.trusted(), Some(Barbarian));
    }

    #[test]
    fn confirmed_panel_and_equipment_survive_a_capture_restart() {
        use crate::scene::Scene;
        let mut tracker = ClassTracker::default();
        let blank = vec![0; 2048 * 1152 * 4];
        let empty = ClassFrame::new(&blank, 2048, 1152).unwrap();
        tracker.observe_scene(empty, Instant::now(), Scene::SoulShards);
        tracker.interrupt_sampling();
        tracker.observe_scene(empty, Instant::now(), Scene::Unknown);
        assert_eq!(tracker.confirmed(), Some(Warlock));
        let mut img = image::open("../../test/fixtures/realms/realm-eternal-weapons.png").unwrap().into_rgba8();
        for pixel in img.pixels_mut() { pixel.0.swap(0, 2); }
        let frame = ClassFrame::new(img.as_raw(), img.width() as _, img.height() as _).unwrap();
        let now = Instant::now();
        tracker.update(frame, now, false);
        tracker.interrupt_sampling();
        assert_eq!(tracker.confirmed(), Some(Barbarian));
        tracker.update(frame, now, true);
        assert_eq!(tracker.confirmed(), None);
    }

    #[test]
    fn missed_lobby_rechecks_skills_and_emblem_after_equipment() {
        let load = |file: &str| {
            let mut img = image::open(format!("../../test/fixtures/{file}.png")).unwrap().into_rgba8();
            for p in img.pixels_mut() { p.0.swap(0, 2); }
            img
        };
        let gear = load("realms/realm-eternal-weapons");
        let gear = ClassFrame::new(gear.as_raw(), gear.width() as _, gear.height() as _).unwrap();
        let now = Instant::now();
        for (file, class) in [
            ("class/eternal-warlock-tree", Warlock),
            ("class/tab-paladin-tree", Paladin),
            ("class/window-warlock", Warlock),
        ] {
            let next = load(file);
            let next = ClassFrame::new(next.as_raw(), 2560, next.height() as usize).unwrap();
            if file == "class/window-warlock" {
                use crate::skill_progress::identity::{Reader, Vote};
                assert_eq!(next.class_tab(), Some(Warlock));
                assert_eq!(Reader::default().read(next.pixels, next.width, next.height), Vote::Skill(Warlock));
                // Reuse one reader, with only the real action bars visible.
                let mut old = load("class/window-tree");
                let mut new = load(file);
                for img in [&mut old, &mut new] {
                    img.as_mut()[..1200 * 2560 * 4].fill(0);
                }
                let old = ClassFrame::new(old.as_raw(), 2560, 1351).unwrap();
                let new = ClassFrame::new(new.as_raw(), 2560, 1351).unwrap();
                let mut tracker = ClassTracker::default();
                for (ms, frame, expected) in [
                    (0, old, None), (110, old, Some(Barbarian)),
                    (220, new, Some(Barbarian)), (330, new, Some(Warlock)),
                    (440, old, Some(Warlock)), (550, old, Some(Barbarian)),
                ] {
                    tracker.update(frame, now + Duration::from_millis(ms), false);
                    assert_eq!(tracker.confirmed(), expected, "windowed bar at {ms}");
                    assert_eq!(tracker.disputed(), matches!(ms, 220 | 440));
                    assert_eq!(tracker.trusted(), expected.filter(|_| !matches!(ms, 220 | 440)));
                }
            }
            let mut tracker = ClassTracker::default();
            for (ms, frame, expected) in [
                (0, gear, Barbarian),
                (2000, next, Barbarian),
                (2110, next, class),
                (2300, gear, Barbarian),
                (2500, next, Barbarian),
                (2610, next, class),
            ] {
                tracker.update(frame, now + Duration::from_millis(ms), false);
                assert_eq!(tracker.confirmed(), Some(expected), "{file} at {ms}");
                assert_eq!(tracker.trusted(), (!matches!(ms, 2000 | 2500)).then_some(expected));
            }
        }
    }

    #[test]
    fn conflicting_page_and_bar_stop_guidance_until_reliable_art_is_visible() {
        use crate::scene::Scene;
        let mut img = image::open("../../test/fixtures/class/window-warlock.png").unwrap().into_rgba8();
        for p in img.pixels_mut() { p.0.swap(0, 2); }
        let frame = ClassFrame::new(img.as_raw(), 2560, 1351).unwrap();
        let now = Instant::now();
        let mut tracker = ClassTracker::default();
        tracker.observe_scene(frame, now, Scene::Expertise);
        assert!(tracker.disputed());
        assert_eq!(tracker.trusted(), None);
        tracker.interrupt_sampling();
        let flash = hud_with_orb([150, 62, 9]);
        let orb = ClassFrame::new(&flash, 2048, 1152).unwrap();
        for ms in [110, 250] {
            tracker.update(orb, now + Duration::from_millis(ms), false);
            assert!(tracker.disputed());
            assert_eq!(tracker.trusted(), None);
        }
        tracker.observe_scene(frame, now + Duration::from_millis(300), Scene::SoulShards);
        assert_eq!(tracker.trusted(), Some(Warlock));
        assert!(!tracker.disputed());
        tracker.observe_scene(frame, now + Duration::from_millis(420), Scene::Expertise);
        assert!(tracker.disputed());
        assert_eq!(tracker.trusted(), None);
        tracker.update(frame, now + Duration::from_millis(550), true);
        assert!(!tracker.disputed());
        assert_eq!(tracker.trusted(), None);
    }

    #[test]
    fn only_weapon_layout_identifies_class_with_an_empty_bar() {
        // A real four-slot controller inventory is the only equipment vote.
        let mut gear = image::load_from_memory(include_bytes!(
            "../../../test/fixtures/controller-inventory.jpg",
        )).unwrap().into_rgba8();
        for pixel in gear.pixels_mut() { pixel.0.swap(0, 2); }
        let inventory = ClassFrame::new(gear.as_raw(), gear.width() as _, gear.height() as _).unwrap();
        let gold = hud_with_orb([174, 132, 79]);
        let gold = ClassFrame::new(&gold, 2048, 1152).unwrap();
        let blank = vec![0; 2048 * 1152 * 4];
        let map = ClassFrame::new(&blank, 2048, 1152).unwrap();
        let mut tracker = ClassTracker::default();
        let now = Instant::now();
        for (ms, frame, lobby, expected) in [
            (0, gold, false, None),
            (100, gold, false, None),
            (116, inventory, false, Some(Barbarian)),
            (240, gold, false, Some(Barbarian)),
            (360, gold, false, Some(Barbarian)),
            (480, gold, false, Some(Barbarian)),
            (60_480, map, false, Some(Barbarian)),
            (60_496, map, true, None),
            (60_512, gold, false, None),
            (60_640, gold, false, None),
        ] {
            tracker.update(frame, now + Duration::from_millis(ms), lobby);
            assert_eq!(tracker.confirmed(), expected, "at {ms} ms");
        }
    }

    #[test]
    fn panel_opening_does_not_promote_a_partial_layout() {
        let plain = hud_with_orb([174, 132, 79]);
        let mut opened = plain.clone();
        for y in [741, 746, 751] {
            for x in 1327..=1347 { paint(&mut opened, x, y, [140, 15, 15]); }
        }
        for y in [21, 26, 31] {
            for x in [1760, 1788] { paint(&mut opened, x, y, [140, 15, 15]); }
        }
        for x in [1597, 1750, 1818] {
            for dy in [590, 595, 689, 699] {
                for column in x-21..=x+21 { paint(&mut opened, column, dy-2, [75; 3]); }
            }
        }
        let frame = ClassFrame::new(&opened, 2048, 1152).unwrap();
        assert!(frame.equipment_visible());
        assert_eq!(frame.weapon_layout(), None);
        check_sequence(&[(0, &plain, None), (16, &opened, None), (120, &opened, None)]);
    }

    #[test]
    fn empty_bar_requires_the_panel_emblem() {
        let now = Instant::now();
        for (name, class) in [
            ("tab-paladin-tree", Paladin),
            ("tab-paladin-bag", Paladin),
            ("tab-paladin-oath-full", Paladin),
            ("tab-paladin-orbs", Paladin),
            ("tab-eternal-warlock-tree", Warlock),
            ("tab-warlock-shards", Warlock),
            ("tab-tree-side", Barbarian),
            ("expertise-side", Barbarian),
        ] {
            let mut img = image::open(format!("../../test/fixtures/class/{name}.png"))
                .unwrap().into_rgba8().into_raw();
            for px in img.chunks_exact_mut(4) { px.swap(0, 2); }
            let mut t = ClassTracker::default();
            let globe = name == "tab-paladin-orbs";
            if name == "expertise-side" {
                img[2560 * 124 * 4..].fill(0);
            }
            let f = ClassFrame::new(&img, 2560, 1440).unwrap();
            assert_eq!(t.actions.read(&img, 2560, 1440), crate::skill_progress::identity::Vote::NoIcon);
            assert_eq!(f.class_tab(), (!globe).then_some(class), "{name}");
            t.update(f, now, false);
            t.update(f, now + Duration::from_millis(50), false);
            assert_eq!(t.confirmed(), None);
            t.update(f, now + Duration::from_millis(110), false);
            assert_eq!(t.confirmed(), (!globe).then_some(class), "{name}");
            t.update(f, now + Duration::from_millis(115), true);
            assert_eq!(t.confirmed(), None);
            if !globe {
                let mut covered = img.clone();
                covered[2560 * 70 * 4..].fill(0);
                assert_eq!(ClassFrame::new(&covered, 2560, 1440).unwrap().class_tab(), None);
                img[2560 * 30 * 4..2560 * 51 * 4].fill(0);
                assert_eq!(ClassFrame::new(&img, 2560, 1440).unwrap().class_tab(), None);
            }
        }
    }

    #[test]
    #[ignore = "Foreground game with an open character panel and HONGHUD_EXPECT_CLASS"]
    fn live_client_emblem() {
        verify_live_class("emblem", |f| f.class_tab());
    }

    #[test]
    #[ignore = "Foreground game with a visible skill bar and HONGHUD_EXPECT_CLASS"]
    fn live_client_bar() {
        use crate::skill_progress::identity::{Reader, Vote};
        let mut reader = Reader::default();
        verify_live_class("bar", |f| match reader.read(f.pixels, f.width, f.height) {
            Vote::Skill(class) => Some(class),
            Vote::NoIcon => None,
            Vote::Conflict => panic!("conflicting action bar"),
        });
    }

    fn verify_live_class(source: &str, mut read: impl FnMut(ClassFrame<'_>) -> Option<CharacterClass>) {
        use crate::capture::{GameWindows, CaptureStatus, ScreenCapturer};
        use windows::Win32::UI::HiDpi::GetDpiForWindow;
        let expected = std::env::var("HONGHUD_EXPECT_CLASS").unwrap();
        unsafe {
            let _ = crate::SetProcessDpiAwarenessContext(crate::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            crate::RoInitialize(crate::RO_INIT_SINGLETHREADED).unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut capture = ScreenCapturer::default();
        let mut buf = crate::capture::ClientBuffer::default();
        let mut tracker = ClassTracker::default();
        let mut hits = 0;
        let mut last_target = None;
        let mut require_return = std::env::var_os("HONGHUD_TEST_REFOCUS").is_some();
        let mut windows = GameWindows::default();
        let mut saw_background = false;
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(120));
            let foreground = windows.foreground();
            if foreground != last_target {
                tracker.interrupt_sampling();
                if require_return && foreground.is_none() && hits >= 3 {
                    assert_eq!(tracker.confirmed().map(CharacterClass::id), Some(expected.as_str()));
                    saw_background = true;
                    capture.detach();
                    eprintln!("background retained {expected}");
                }
                if saw_background && foreground.is_some() {
                    assert_eq!(tracker.confirmed().map(CharacterClass::id), Some(expected.as_str()));
                    require_return = false;
                }
                hits = 0;
                last_target = foreground;
            }
            let Some(target) = foreground else { continue };
            capture.attach_window(target);
            if !matches!(capture.grab(&mut buf), CaptureStatus::NewFrame) { continue; }
            let f = ClassFrame::new(&buf, target.width, target.height).unwrap();
            let Some(class) = read(f) else {
                hits = 0;
                continue;
            };
            tracker.update(f, Instant::now(), false);
            if hits < 3 { eprintln!("{} {}x{} dpi={} {source}={class:?} confirmed={:?}",
                capture.backend(), target.width, target.height,
                unsafe { GetDpiForWindow(target.hwnd) }, tracker.confirmed()); }
            assert_eq!(class.id(), expected);
            hits += 1;
            if hits == 3 && !require_return {
                assert_eq!(tracker.confirmed(), Some(class));
                return;
            }
        }
        panic!("Only {hits} readable {source} frames");
    }

    #[test]
    fn restored_window_requires_an_unobstructed_panel() {
        let mut tracker = ClassTracker::default();
        let now = Instant::now();
        for (ms, visible, expected) in [
            (0, false, None), (120, true, None), (240, true, Some(Barbarian)),
            (360, false, Some(Barbarian)),
        ] {
            let name = if visible { "restored-tab" } else { "restored-covered" };
            let mut img = image::open(format!("../../test/fixtures/class/{name}.png")).unwrap().into_rgba8();
            for pixel in img.pixels_mut() { pixel.0.swap(0, 2); }
            let f = ClassFrame::new(img.as_raw(), 2542, 1333).unwrap();
            assert_eq!(f.class_tab(), visible.then_some(Barbarian));
            tracker.update(f, now + Duration::from_millis(ms), false);
            assert_eq!(tracker.confirmed(), expected);
        }
    }

    #[test]
    fn right_anchored_tabs_survive_client_resize() {
        use image::imageops::{crop_imm, resize, FilterType};
        use CharacterClass::*;
        for (name, class) in [
            ("tab-paladin-tree", Paladin),
            ("tab-tree-side", Barbarian),
            ("tab-eternal-warlock-tree", Warlock),
            ("window-warlock", Warlock),
            ("window-tree", Barbarian),
        ] {
            let mut source = image::open(format!("../../test/fixtures/class/{name}.png")).unwrap().into_rgba8();
            for pixel in source.pixels_mut() { pixel.0.swap(0, 2); }
            let corner = crop_imm(&source, source.width() - 360, 0, 360, 135).to_image();
            for (w, h) in [(1920, 1080), (1600, 900), (3440, 1440), (1920, 1200), (3840, 2160)] {
                let scaled = |n: u32| (n * h + source.height() / 2) / source.height();
                let patch = resize(&corner, scaled(360), scaled(135), FilterType::Triangle);
                let mut img = image::RgbaImage::new(w, h);
                image::imageops::replace(&mut img, &patch, (w - patch.width()).into(), 0);
                let read = |img: &image::RgbaImage| {
                    ClassFrame::new(img.as_raw(), w as usize, h as usize).unwrap().class_tab()
                };
                assert_eq!(read(&img), Some(class), "{name} {w}x{h}");
                img.as_mut()[..(w * scaled(65) * 4) as usize].fill(0);
                assert_eq!(read(&img), None);
            }
        }
    }

    #[test]
    fn seasonal_hud_and_map_preserve_the_confirmed_class() {
        let path = std::path::Path::new("../../test/fixtures/realms");
        let load = |name: &str| {
            let mut im = image::open(path.join(name)).unwrap().into_rgba8();
            for pixel in im.pixels_mut() { pixel.0.swap(0, 2); }
            im
        };
        let slots = load("realm-eternal-weapons.png");
        let gear = ClassFrame::new(slots.as_raw(), slots.width() as _, slots.height() as _).unwrap();
        assert!(gear.equipment_visible());
        assert_eq!(gear.weapon_layout(), Some(Barbarian));
        let hud = load("realm-season-hud.png");
        let map = load("realm-season-map.png");
        let hud = ClassFrame::new(hud.as_raw(), hud.width() as _, hud.height() as _).unwrap();
        let map = ClassFrame::new(map.as_raw(), map.width() as _, map.height() as _).unwrap();
        let now = Instant::now();
        let mut tracker = ClassTracker::default();
        for (ms, frame, expected) in [
            (0, hud, None), (120, hud, Some(Barbarian)), (240, map, Some(Barbarian)),
            (60_240, map, Some(Barbarian)), (60_360, hud, Some(Barbarian)),
            (60_480, gear, Some(Barbarian)),
        ] {
            assert!(!frame.character_selection());
            tracker.update(frame, now + Duration::from_millis(ms), false);
            assert_eq!(tracker.confirmed(), expected);
        }
    }

    #[test]
    fn equipment_confirms_without_an_orb_and_the_lobby_clears_confirmation() {
        let mut gear = vec![0; 2048 * 1152 * 4];
        let red = [140, 15, 15];
        for y in [741, 746, 751] {
            for x in [1327, 1331, 1337, 1343, 1347] {
                paint(&mut gear, x, y, red);
            }
        }
        for y in [21, 26, 31] {
            for x in [1760, 1788] {
                paint(&mut gear, x, y, red);
            }
        }
        for (x, top, bottom) in [
            (1597, 590, 699),
            (1750, 595, 689),
            (1818, 595, 689),
            (1980, 590, 699),
        ] {
            for y in [top, bottom] {
                for column in x - 21..=x + 21 {
                    paint(&mut gear, column, y - 2, [75; 3]);
                }
            }
        }
        let hidden = vec![0; gear.len()];
        let mut lobby = vec![0; gear.len()];
        selection::fixtures::draw(&mut lobby, 2048, 0, true, None);
        let now = Instant::now();
        let mut tracker = ClassTracker::default();
        for (ms, pixels, expected) in [
            (0, &gear, Some(Barbarian)),
            (120, &hidden, Some(Barbarian)),
            (136, &lobby, None),
            (152, &hidden, None),
        ] {
            let frame = ClassFrame::new(pixels, 2048, 1152).unwrap();
            tracker.update(frame, now + Duration::from_millis(ms), frame.character_selection());
            assert_eq!(tracker.confirmed(), expected);
        }
    }
}
