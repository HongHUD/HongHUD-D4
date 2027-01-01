use crate::telemetry::{self, Level};
mod client_buffer;
pub(crate) use client_buffer::{ClientBuffer, FrameSource};
mod game_window;
mod input;
pub(crate) use input::InputWake;
pub(crate) use game_window::GameWindows;
mod readback;
#[cfg(test)]
pub(crate) use readback::receive as read_staging;
mod plan;
pub(crate) use plan::{FrameInput, Pixels, Receipt, Request};
pub(crate) use readback::{Group as ReadbackGroup, Transfer as ReadbackTransfer};
mod wgc;
mod whispers;
mod hud;
pub(crate) mod prompts;
#[cfg(test)]
pub(crate) use hud::locate_bar;
mod vision;
pub(crate) use vision::panels;
pub(crate) use vision::{BarPose, CardEvidence, Evidence, SlotObservation};
#[cfg(test)]
pub(crate) use vision::tests::gpu_reader;
#[cfg(test)]
pub(crate) use whispers::tests::hardware as replay_whispers;
#[cfg(test)]
mod window_replay;
use std::time::{Duration, Instant};
use windows::core::{factory, Error};
use windows::Graphics::Capture::GraphicsCaptureItem;
use windows::Win32::Foundation::{E_INVALIDARG, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, GetSystemMetrics, GetWindowRect, IsWindow,
    SM_CXSCREEN, SM_CYSCREEN,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureStatus {
    NewFrame,
    // Only an empty poll (or the same source sample) can retain a valid cache.
    Unchanged,
    // Discard the old evidence without necessarily destroying a working pool.
    InvalidFrame,
    Error,
}

impl CaptureStatus {
    pub(crate) fn invalidates(self) -> bool {
        matches!(self, Self::InvalidFrame | Self::Error)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum CaptureScene {
    Idle,
    Equipment,
    Tree,
    Warplan,
}

#[derive(Default)]
pub struct CapturePace {
    next: Option<Instant>,
    active_until: Option<Instant>,
    equipment_hover: Option<EquipmentHover>,
    recovered_hover: bool,
    still_samples: usize,
}

enum EquipmentHover {
    Waiting(Instant),
    Confirming { started: Instant },
    Finished,
}

const EQUIPMENT_ACTIVE_INTERVAL: Duration = Duration::from_millis(30);
const EQUIPMENT_HOVER_WINDOW: Duration = Duration::from_millis(320);
const EQUIPMENT_CONFIRMATION_WINDOW: Duration = Duration::from_millis(100);

impl CapturePace {
    pub fn ready(&self, now: Instant) -> bool {
        self.next.is_none_or(|next| now >= next)
    }

    pub fn wake(&mut self) {
        *self = Self::default();
    }

    pub fn expedite(&mut self, now: Instant, interval: Duration) {
        let deadline = now + interval;
        self.next = Some(self.next.map_or(deadline, |next| next.min(deadline)));
    }

    pub fn expedite_confirmation(&mut self, now: Instant) {
        self.expedite(now, Duration::from_millis(16));
    }

    pub fn activity(&mut self, now: Instant, scene: CaptureScene) {
        let ms = match scene {
            CaptureScene::Idle => return,
            CaptureScene::Equipment => 150,
            CaptureScene::Tree | CaptureScene::Warplan => 100,
        };
        self.start_burst(now, Duration::from_millis(ms));
    }

    // A physical input edge requests a new observation, never a mode change.
    // Keep the capture rate bounded even during rapid alternating inputs.
    pub(crate) fn input_activity(&mut self, now: Instant, scene: CaptureScene) {
        // A hint cannot cancel a live mouse hover. Layout changes reset it
        // only after the game has actually repainted the panel.
        if matches!(scene, CaptureScene::Equipment)
            && self.active(now) && self.equipment_hover_started().is_some()
        {
            self.expedite_confirmation(now);
            return;
        }
        if matches!(scene, CaptureScene::Idle) {
            self.start_burst(now, Duration::from_millis(64));
        } else {
            self.activity(now, scene);
        }
    }

    pub fn equipment_hover(&mut self, now: Instant) {
        self.equipment_hover = Some(EquipmentHover::Waiting(now));
        self.recovered_hover = false;
        // Keep sampling through the tooltip's hover delay and fade-in.
        self.start_burst(now, EQUIPMENT_HOVER_WINDOW);
    }

    pub fn equipment_hover_started(&self) -> Option<Instant> {
        match self.equipment_hover {
            Some(EquipmentHover::Waiting(started) | EquipmentHover::Confirming { started, .. }) => {
                Some(started)
            }
            _ => None,
        }
    }

    pub fn observe_equipment_hover(&mut self, now: Instant, ocr_ready: bool) {
        if ocr_ready {
            self.finish_equipment_hover();
        } else if let Some(EquipmentHover::Waiting(started)) = self.equipment_hover {
            self.equipment_hover = Some(EquipmentHover::Confirming { started });
            self.active_until = Some(now + EQUIPMENT_CONFIRMATION_WINDOW);
        }
    }

    // A fading rail from the previous slot can consume all available
    // confirmation reads before the new card exists. Only after the
    // scanner discarded it, resume this pointer move's original wait.
    pub fn recover_equipment_hover(&mut self, now: Instant) -> bool {
        let Some(EquipmentHover::Confirming { started, .. }) = self.equipment_hover else {
            return false;
        };
        let until = started + EQUIPMENT_HOVER_WINDOW;
        if self.recovered_hover || now + EQUIPMENT_CONFIRMATION_WINDOW > until {
            return false;
        }
        self.recovered_hover = true;
        self.equipment_hover = Some(EquipmentHover::Waiting(started));
        self.active_until = Some(until);
        true
    }

    fn finish_equipment_hover(&mut self) {
        self.equipment_hover = Some(EquipmentHover::Finished);
        self.active_until = None;
    }

    pub fn equipment_scan_activity(&mut self, now: Instant) {
        // A hover owns its burst. Later scanner activity cannot rearm it.
        if self.equipment_hover.is_none() {
            self.activity(now, CaptureScene::Equipment);
        }
    }

    fn start_burst(&mut self, now: Instant, duration: Duration) {
        // A new burst can interrupt a long wait. Repeated input during that
        // burst extends it without skipping the minimum readback interval.
        if !self.active(now) {
            self.next = None;
        }
        self.active_until = Some(now + duration);
        self.still_samples = 0;
    }

    fn active(&self, now: Instant) -> bool {
        self.active_until.is_some_and(|until| now < until)
    }

    pub fn sampled(&mut self, now: Instant, status: CaptureStatus, scene: CaptureScene) {
        // Keep the last confirmation opportunity. An empty WGC poll does
        // not prove stability and must not consume a fresh-frame allowance.
        if matches!(scene, CaptureScene::Equipment)
            && matches!(self.equipment_hover, Some(EquipmentHover::Confirming { .. }))
            && !self.active(now)
        {
            self.finish_equipment_hover();
        }
        // WGC can keep delivering frames for an otherwise static UI, so
        // only scene or input activity keeps an active scene in its burst.
        let interval = match (status, scene, self.active(now)) {
            (CaptureStatus::Error | CaptureStatus::InvalidFrame, _, _) => Duration::from_millis(30),
            (_, CaptureScene::Idle, true) => Duration::from_millis(16),
            (_, CaptureScene::Idle, false) => Duration::from_millis(96),
            // Only a located card gets fast reads, bounded by the original
            // 100 ms window. Blank space remains at 30 ms.
            (_, CaptureScene::Equipment, true) if matches!(
                self.equipment_hover, Some(EquipmentHover::Confirming { .. })
            ) => match status {
                CaptureStatus::Unchanged => Duration::from_millis(3),
                _ => Duration::from_millis(14),
            },
            (_, CaptureScene::Equipment, true) => EQUIPMENT_ACTIVE_INTERVAL,
            (_, CaptureScene::Equipment, false) => Duration::from_millis(70),
            (_, CaptureScene::Tree | CaptureScene::Warplan, true) => Duration::from_millis(16),
            (_, CaptureScene::Tree | CaptureScene::Warplan, false) => {
                // The war plan is fixed while its tab, cursor and readings
                // are still. Avoid copying a full 1440p frame at tree rates.
                let delays = if matches!(scene, CaptureScene::Warplan) {
                    [32, 48, 64, 112]
                } else {
                    [24, 32, 48, 64]
                };
                let delay = delays[self.still_samples];
                self.still_samples = (self.still_samples + 1).min(delays.len() - 1);
                Duration::from_millis(delay)
            }
        };
        self.next = Some(now + interval);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowTarget {
    pub hwnd: HWND,
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
}

impl WindowTarget {
    // Measure the physical client area before attaching WGC. Keep smaller
    // foreground windows available to position the pause notice.
    pub(crate) fn supports_guidance(self) -> bool {
        self.height >= 1080
    }

    pub fn local_pointer(self, x: i32, y: i32) -> (i32, i32) {
        (x - self.left, y - self.top)
    }

    pub fn same_surface(self, other: Self) -> bool {
        (self.hwnd, self.width, self.height) == (other.hwnd, other.width, other.height)
    }
}

pub fn get_mouse_state() -> Option<(i32, i32, bool)> {
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        let lbtn = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
        Some((pt.x, pt.y, lbtn))
    }
}

fn client_offset(target: WindowTarget, size: (usize, usize), outer: RECT) -> Option<(usize, usize)> {
    if (outer.right - outer.left, outer.bottom - outer.top) != (size.0 as i32, size.1 as i32) {
        return None;
    }
    let x = usize::try_from(target.left - outer.left).ok()?;
    let y = usize::try_from(target.top - outer.top).ok()?;
    (x + target.width <= size.0 && y + target.height <= size.1).then_some((x, y))
}

fn capture_origin(target: WindowTarget, size: (usize, usize)) -> Option<(usize, usize)> {
    if size == (target.width, target.height) {
        return Some((0, 0));
    }
    let mut outer = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(
            target.hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut outer as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        ).is_ok() {
            if let Some(offset) = client_offset(target, size, outer) {
                return Some(offset);
            }
        }
        GetWindowRect(target.hwnd, &mut outer).ok()?;
    }
    client_offset(target, size, outer)
}

#[test]
fn wgc_client_coordinates_exclude_chrome_and_reject_stale_frames() {
    let target = WindowTarget { hwnd: HWND::default(), left: 0, top: 38, width: 2560, height: 1351 };
    let outer = RECT { left: -1, top: 0, right: 2561, bottom: 1390 };
    assert_eq!(client_offset(target, (2562, 1390), outer), Some((1, 38)));
    assert_eq!(client_offset(target, (2560, 1440), outer), None);
    assert_eq!(client_offset(WindowTarget { top: 40, ..target }, (2562, 1390), outer), None);
    let full = WindowTarget { top: 0, height: 1440, ..target };
    assert_eq!(capture_origin(full, (2560, 1440)), Some((0, 0)));
}

fn client_target(hwnd: HWND) -> Option<WindowTarget> {
    unsafe {
        let mut r = RECT::default();
        let mut origin = POINT::default();
        GetClientRect(hwnd, &mut r).ok()?;
        if !ClientToScreen(hwnd, &mut origin).as_bool() {
            return None;
        }
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w <= 0 || h <= 0 {
            return None;
        }
        Some(WindowTarget {
            hwnd,
            left: origin.x,
            top: origin.y,
            width: w as usize,
            height: h as usize,
        })
    }
}

pub fn primary_screen_size() -> (usize, usize) {
    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN).max(640) as usize;
        let h = GetSystemMetrics(SM_CYSCREEN).max(480) as usize;
        (w, h)
    }
}

// Production only captures the game HWND. The separate latency example
// measures the final composite and supplies its own WGC item.
fn window_pool(hwnd: HWND) -> windows::core::Result<wgc::FramePool> {
    unsafe {
        if hwnd.0.is_null() || !IsWindow(hwnd).as_bool() {
            return Err(Error::new(E_INVALIDARG, "Invalid capture window"));
        }
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        wgc::FramePool::create(interop.CreateForWindow(hwnd)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guidance_uses_client_height_not_desktop_or_window_position() {
        let target = WindowTarget { hwnd: HWND::default(), left: 0, top: 0, width: 1920, height: 1080 };
        assert!(target.supports_guidance());
        assert!(WindowTarget { left: -2560, width: 2560, height: 1351, ..target }.supports_guidance());
        assert!(!WindowTarget { height: 1079, ..target }.supports_guidance());
        assert!(!WindowTarget { width: 1024, height: 576, ..target }.supports_guidance());
    }

    #[test]
    fn moving_to_a_negative_monitor_preserves_only_window_local_coordinates() {
        let old = WindowTarget { hwnd: HWND::default(), left: 0, top: 0, width: 1920, height: 1080 };
        let moved = WindowTarget { left: -1920, top: 100, ..old };
        assert!(old.same_surface(moved));
        assert_ne!(old, moved);
        assert_eq!(old.local_pointer(20, 40), moved.local_pointer(-1900, 140));
        assert_eq!(moved.local_pointer(20, 40), (1940, -60));
        assert!(!old.same_surface(WindowTarget { width: 2560, ..old }));
        assert!(!old.same_surface(WindowTarget { height: 1200, ..old }));
        assert!(!old.same_surface(WindowTarget { hwnd: HWND(std::ptr::dangling_mut()), ..old }));
    }


    #[test]
    fn input_hint_wakes_a_waiting_capture_without_resetting_a_live_hover() {
        let now = Instant::now();
        for scene in [CaptureScene::Idle, CaptureScene::Equipment, CaptureScene::Tree, CaptureScene::Warplan] {
            let mut pace = CapturePace {
                next: Some(now + Duration::from_millis(70)),
                ..Default::default()
            };
            pace.input_activity(now, scene);
            assert!(pace.ready(now));
            assert!(pace.active(now));
            assert!(pace.equipment_hover_started().is_none());
        }
        let mut pace = CapturePace::default();
        pace.equipment_hover(now);
        let until = pace.active_until;
        pace.input_activity(now, CaptureScene::Equipment);
        assert_eq!(pace.equipment_hover_started(), Some(now));
        assert_eq!(pace.active_until, until);
    }

    #[test]
    fn idle_readbacks_stay_at_96_ms_and_wake_resumes_immediately() {
        let start = Instant::now();
        let mut pace = CapturePace::default();
        let mut reads = 0;
        for ms in 0..1000 {
            let now = start + Duration::from_millis(ms);
            if pace.ready(now) {
                reads += 1;
                pace.sampled(now, CaptureStatus::NewFrame, CaptureScene::Idle);
            }
        }
        assert_eq!(reads, 11);
        println!("idle schedule allowed {reads} readbacks in 1 simulated second");
        pace.wake();
        assert!(pace.ready(start));
    }

    #[test]
    fn pending_scene_gets_a_prompt_follow_up_without_changing_the_idle_schedule() {
        let start = Instant::now();
        let mut pace = CapturePace::default();
        pace.sampled(start, CaptureStatus::NewFrame, CaptureScene::Idle);
        pace.expedite_confirmation(start);
        assert!(!pace.ready(start + Duration::from_millis(15)));
        let follow_up = start + Duration::from_millis(16);
        assert!(pace.ready(follow_up));

        pace.sampled(follow_up, CaptureStatus::Unchanged, CaptureScene::Idle);
        assert!(!pace.ready(follow_up + Duration::from_millis(95)));
        assert!(pace.ready(follow_up + Duration::from_millis(96)));
    }

    #[test]
    fn equipment_burst_wakes_at_once_and_repeated_motion_keeps_its_cap() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let scene = CaptureScene::Equipment;
        let mut pace = CapturePace::default();
        pace.sampled(start, CaptureStatus::NewFrame, scene);
        assert!(!pace.ready(at(69)));
        assert!(pace.ready(at(70)));
        pace.activity(at(20), scene);
        assert!(pace.ready(at(20)));
        pace.sampled(at(20), CaptureStatus::NewFrame, scene);
        pace.activity(at(29), scene);
        assert!(!pace.ready(at(49)));
        assert!(pace.ready(at(50)));
        pace.sampled(at(179), CaptureStatus::NewFrame, scene);
        assert!(!pace.ready(at(248)));
        assert!(pace.ready(at(249)));
    }

    #[test]
    fn equipment_hover_samples_through_fade_in_and_expires_over_blank_space() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let scene = CaptureScene::Equipment;
        let mut pace = CapturePace::default();
        pace.equipment_hover(start);
        pace.sampled(start, CaptureStatus::NewFrame, scene);
        pace.equipment_hover(at(10));
        assert!(!pace.ready(at(29)));
        assert!(pace.ready(at(30)));
        pace.sampled(at(270), CaptureStatus::NewFrame, scene);
        assert!(pace.ready(at(300)));
        pace.sampled(at(330), CaptureStatus::NewFrame, scene);
        assert!(!pace.ready(at(399)));
        assert!(pace.ready(at(400)));
    }

    #[test]
    fn confirming_hover_returns_to_equipment_idle_as_soon_as_ocr_is_ready() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let scene = CaptureScene::Equipment;
        let mut pace = CapturePace::default();
        pace.equipment_hover(start);
        assert_eq!(pace.equipment_hover_started(), Some(start));
        pace.observe_equipment_hover(at(210), false);
        pace.sampled(at(210), CaptureStatus::NewFrame, scene);
        assert!(!pace.ready(at(223)));
        assert!(pace.ready(at(224)));
        pace.observe_equipment_hover(at(240), true);
        pace.sampled(at(240), CaptureStatus::NewFrame, scene);
        pace.equipment_scan_activity(at(250));
        assert_eq!(pace.equipment_hover_started(), None);
        assert!(!pace.ready(at(309)));
        assert!(pace.ready(at(310)));
        pace.equipment_hover(at(260));
        assert!(pace.ready(at(260)));
        assert_eq!(pace.equipment_hover_started(), Some(at(260)));
        pace.wake();
        assert_eq!(pace.equipment_hover_started(), None);
    }

    #[test]
    fn equipment_confirmation_is_bounded_and_a_new_hover_replaces_it() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let scene = CaptureScene::Equipment;
        let mut pace = CapturePace::default();
        pace.equipment_hover(start);
        for ms in [200, 230, 260] {
            pace.observe_equipment_hover(at(ms), false);
            pace.sampled(at(ms), CaptureStatus::NewFrame, scene);
            assert!(pace.ready(at(ms + 30)));
        }
        pace.sampled(at(290), CaptureStatus::Unchanged, scene);
        assert!(!pace.ready(at(292)));
        assert!(pace.ready(at(293)));
        pace.sampled(at(293), CaptureStatus::Unchanged, scene);
        assert!(pace.ready(at(296)));
        pace.sampled(at(306), CaptureStatus::NewFrame, scene);
        assert_eq!(pace.equipment_hover_started(), None);
        assert!(!pace.ready(at(375)));
        assert!(pace.ready(at(376)));

        pace.equipment_hover(at(320));
        pace.observe_equipment_hover(at(520), false);
        pace.sampled(at(520), CaptureStatus::NewFrame, scene);
        pace.sampled(at(591), CaptureStatus::NewFrame, scene);
        assert!(pace.ready(at(607)));
        pace.equipment_hover(at(610));
        pace.observe_equipment_hover(at(820), false);
        pace.sampled(at(820), CaptureStatus::NewFrame, scene);
        pace.equipment_hover(at(825));
        assert_eq!(pace.equipment_hover_started(), Some(at(825)));
        assert!(pace.ready(at(850)));
        pace.sampled(at(950), CaptureStatus::NewFrame, scene);
        assert!(pace.ready(at(980)));
    }

    #[test]
    fn an_abandoned_rail_resumes_the_same_hover_until_real_confirmation() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let scene = CaptureScene::Equipment;
        let mut pace = CapturePace::default();
        pace.equipment_hover(start);
        // First-row slot 4. The early rail disappeared on two fresh
        // frames. The original cadence dropped to 70 ms at ~154 ms.
        pace.observe_equipment_hover(at(55), false);
        pace.sampled(at(55), CaptureStatus::NewFrame, scene);
        pace.sampled(at(88), CaptureStatus::NewFrame, scene);
        assert!(pace.recover_equipment_hover(at(121)));
        pace.sampled(at(121), CaptureStatus::NewFrame, scene);
        pace.sampled(at(154), CaptureStatus::NewFrame, scene);
        assert_eq!(pace.equipment_hover_started(), Some(start));
        assert!(!pace.ready(at(183)));
        assert!(pace.ready(at(184)));
        pace.sampled(at(184), CaptureStatus::NewFrame, scene);
        pace.observe_equipment_hover(at(215), false);
        pace.sampled(at(215), CaptureStatus::NewFrame, scene);
        assert!(pace.ready(at(245)));
        pace.observe_equipment_hover(at(245), true);
        pace.sampled(at(245), CaptureStatus::NewFrame, scene);
        pace.recover_equipment_hover(at(250));
        assert_eq!(pace.equipment_hover_started(), None);
        assert!(!pace.ready(at(314)));
        assert!(pace.ready(at(315)));
    }

    #[test]
    fn repeated_blanks_and_stationary_controller_frames_never_rearm_a_burst() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let scene = CaptureScene::Equipment;
        let mut pace = CapturePace::default();
        pace.recover_equipment_hover(start);
        pace.sampled(start, CaptureStatus::NewFrame, scene);
        assert!(!pace.ready(at(69)));
        pace.equipment_hover(at(100));
        pace.observe_equipment_hover(at(160), false);
        pace.recover_equipment_hover(at(220));
        assert_eq!(pace.active_until, Some(at(420)));
        pace.recover_equipment_hover(at(280));
        pace.sampled(at(420), CaptureStatus::NewFrame, scene);
        assert!(!pace.ready(at(489)));
        assert!(pace.ready(at(490)));
        pace.equipment_hover(at(500));
        pace.observe_equipment_hover(at(555), false);
        pace.recover_equipment_hover(at(615));
        pace.observe_equipment_hover(at(650), false);
        assert!(!pace.recover_equipment_hover(at(710)));
        assert_eq!(pace.active_until, Some(at(750)));
        pace.sampled(at(740), CaptureStatus::NewFrame, scene);
        assert!(pace.ready(at(756)));
        pace.sampled(at(756), CaptureStatus::NewFrame, scene);
        for frame in 0..60 {
            let ms = 756 + 70 * frame;
            pace.recover_equipment_hover(at(ms));
            assert!(!pace.ready(at(ms + 69)));
            assert!(pace.ready(at(ms + 70)));
            pace.sampled(at(ms + 70), CaptureStatus::NewFrame, scene);
        }
    }

    #[test]
    fn still_warplan_backs_off_and_input_can_wake_it() {
        let mut pace = CapturePace::default();
        let mut now = Instant::now();
        for ms in [32, 48, 64, 112, 112] {
            pace.sampled(now, CaptureStatus::NewFrame, CaptureScene::Warplan);
            assert!(!pace.ready(now + Duration::from_millis(ms - 1)));
            now += Duration::from_millis(ms);
            assert!(pace.ready(now));
        }
        pace.sampled(now, CaptureStatus::NewFrame, CaptureScene::Warplan);
        pace.activity(now, CaptureScene::Warplan);
        assert!(pace.ready(now));
        pace.sampled(now, CaptureStatus::NewFrame, CaptureScene::Warplan);
        assert!(!pace.ready(now + Duration::from_millis(15)));
        assert!(pace.ready(now + Duration::from_millis(16)));
    }

    #[test]
    fn tree_drag_and_tracking_back_off_even_when_frames_keep_arriving() {
        let mut now = Instant::now();
        let scene = CaptureScene::Tree;
        let mut pace = CapturePace::default();
        pace.activity(now, scene);
        pace.sampled(now, CaptureStatus::Unchanged, scene);
        assert!(!pace.ready(now + Duration::from_millis(15)));
        assert!(pace.ready(now + Duration::from_millis(16)));
        now += Duration::from_millis(100);
        for delay in [24, 32, 48, 64, 64] {
            pace.sampled(now, CaptureStatus::NewFrame, scene);
            assert!(!pace.ready(now + Duration::from_millis(delay - 1)));
            now += Duration::from_millis(delay);
            assert!(pace.ready(now));
        }
        pace.sampled(now, CaptureStatus::NewFrame, scene);
        pace.activity(now + Duration::from_millis(1), scene);
        assert!(pace.ready(now + Duration::from_millis(1)));
    }

    #[test]
    fn failures_retry_after_30_ms_in_each_scene() {
        let now = Instant::now();
        for scene in [CaptureScene::Idle, CaptureScene::Equipment, CaptureScene::Tree] {
            for status in [CaptureStatus::InvalidFrame, CaptureStatus::Error] {
                let mut pace = CapturePace::default();
                pace.activity(now, scene);
                pace.sampled(now, status, scene);
                assert!(!pace.ready(now + Duration::from_millis(29)), "{scene:?}");
                assert!(pace.ready(now + Duration::from_millis(30)), "{scene:?}");
            }
        }
    }
}

/// Failed sessions stop publishing immediately. A transient device or window
/// transition shouldn't require a restart or expose other desktop windows.
#[derive(Default)]
struct Recovery {
    retry_at: Option<Instant>,
    failures: u32,
    awaiting_first: Option<Instant>,
}

impl Recovery {
    fn failed(&mut self, now: Instant) {
        let delay = Duration::from_millis(125 << self.failures.min(5));
        self.retry_at = Some(now + delay);
        self.failures = self.failures.saturating_add(1);
        self.awaiting_first = None;
    }

    fn ready(&self, now: Instant) -> bool {
        self.retry_at.is_none_or(|deadline| now >= deadline)
    }

    fn started(&mut self, now: Instant) {
        // A static window may stop delivering frames after its first one.
        self.awaiting_first = Some(now + Duration::from_secs(3));
    }

    fn timed_out(&self, now: Instant) -> bool {
        self.awaiting_first.is_some_and(|deadline| now >= deadline)
    }

    // A malformed frame starts one wait for replacement. Repeated bad frames
    // must not extend it. A healthy static session has no deadline at all.
    fn observe(&mut self, now: Instant, status: CaptureStatus) -> CaptureStatus {
        match status {
            CaptureStatus::NewFrame => *self = Self::default(),
            CaptureStatus::InvalidFrame if self.awaiting_first.is_none() => self.started(now),
            _ => {}
        }
        if status == CaptureStatus::Error || self.timed_out(now) {
            self.failed(now);
            CaptureStatus::Error
        } else {
            status
        }
    }
}

#[derive(Default)]
pub struct ScreenCapturer {
    wgc: Option<wgc::FramePool>,
    vision: Option<vision::Detector>,
    vision_retry: crate::background::SearchBackoff,
    evidence: Evidence,
    request: Request,
    sequence: u64,
    pixels: Pixels,
    recovery: Recovery,
    target: Option<WindowTarget>,
    pub width: usize,
    pub height: usize,
}

impl ScreenCapturer {
    /// Local segment allocation for this process on the capture adapter.
    /// This is not total installed VRAM or utilization of the GPU.
    pub(crate) fn local_video_bytes(&self) -> Option<u64> {
        use windows::core::Interface;
        use windows::Win32::Graphics::Dxgi::{
            IDXGIDevice, IDXGIAdapter3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
        };
        let device: IDXGIDevice = self.wgc.as_ref()?.device.cast().ok()?;
        unsafe {
            let adapter: IDXGIAdapter3 = device.GetAdapter().ok()?.cast().ok()?;
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).ok()?;
            Some(info.CurrentUsage)
        }
    }

    fn invalidate(&mut self) {
        (self.width, self.height) = (0, 0);
        self.evidence = Evidence::default();
        self.pixels = Pixels::Client;
    }

    pub fn attach_window(&mut self, target: WindowTarget) {
        if self.target.is_none_or(|previous| previous.hwnd != target.hwnd) {
            self.detach();
        } else if self.target.is_some_and(|old| !old.same_surface(target)) {
            self.invalidate();
            self.recovery.started(Instant::now());
        }
        self.target = Some(target);
        if self.wgc.is_some() {
            if self.vision.is_none() && self.vision_retry.ready(Instant::now()) {
                self.attach_vision();
            }
            return;
        }
        if !self.recovery.ready(Instant::now()) {
            return;
        }
        match window_pool(target.hwnd) {
            Ok(mut wgc) => {
                if self.recovery.failures != 0 {
                    wgc.group = ReadbackGroup::Rebuilt;
                }
                self.recovery.started(Instant::now());
                self.wgc = Some(wgc);
                self.vision_retry.reset();
                self.attach_vision();
                telemetry::event(Level::Info, "capture_wgc_ready", "WGC capture initialized");
            }
            Err(error) => {
                if self.recovery.failures == 0 {
                    telemetry::event(Level::Warn, "capture_wgc_init_failed", format_args!("{error}"));
                }
                self.recovery.failed(Instant::now());
            }
        }
    }

    fn attach_vision(&mut self) {
        let Some(wgc) = &self.wgc else { return };
        match vision::Detector::new(&wgc.device) {
            Ok(detector) => self.vision = Some(detector),
            Err(e) => {
                self.vision_retry.failed(Instant::now());
                telemetry::event(Level::Warn, "scene_gpu_init", format_args!("{e}"));
            }
        }
    }

    pub fn detach(&mut self) {
        *self = Self::default();
    }

    pub fn backend(&self) -> &'static str {
        "WGC"
    }

    // Copy the timestamp of an accepted WGC sample, never a wall clock or a
    // guess for a frame without SystemRelativeTime.
    pub(crate) fn source_time_100ns(&self) -> Option<i64> {
        self.wgc.as_ref()?.source_time
    }

    // WGC timestamps use the QPC clock in 100 ns units.
    pub fn trace_source_time(&self) -> Option<Instant> {
        use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
        let source = self.source_time_100ns()?;
        let (mut ticks, mut freq) = (0, 0);
        unsafe { QueryPerformanceFrequency(&mut freq).ok()? };
        let now = Instant::now();
        unsafe { QueryPerformanceCounter(&mut ticks).ok()? };
        let age = (i128::from(ticks) * 10_000_000).checked_div(i128::from(freq))? - i128::from(source);
        // Some compositors report a scheduled presentation in the future.
        // Keep that signed offset for diagnostics, never for scheduling.
        let delta = Duration::from_nanos((age.abs() * 100).try_into().ok()?);
        if age < 0 { now.checked_add(delta) } else { now.checked_sub(delta) }
    }

    pub(crate) fn evidence(&self) -> Evidence {
        self.evidence
    }

    pub(crate) fn panel_evidence(&self) -> Option<&panels::Evidence> {
        self.vision.as_ref()?.panels.evidence()
    }

    pub(crate) fn request(
        &mut self,
        request: Request,
        matcher: Option<&crate::matcher::SkillTreeMatcher>,
    ) {
        self.request = request;
        if let Some(detector) = self.vision.as_mut() {
            detector.panels.request(request.panel, matcher);
            detector.request_slot = request.slot;
            detector.request_cards = request.cards;
            detector.slot = SlotObservation::Uncertain;
        }
    }

    pub(crate) fn reduced_scene(&self) -> Option<crate::scene::Scene> {
        self.pixels.reduced_scene()
    }

    pub(crate) fn input<'a>(&'a self, client: &'a ClientBuffer) -> Option<FrameInput<'a>> {
        self.pixels.input(client, (self.width, self.height))
    }

    pub(crate) fn receipt(&self, scene: crate::scene::Scene, input: crate::scene::PanelInput) -> Receipt {
        let payload = match self.pixels {
            Pixels::Client => self.width * self.height * 4,
            Pixels::Selection | Pixels::EvidenceOnly => 0,
        };
        self.request.receipt(self.sequence, (self.width, self.height), self.pixels, input,
                             scene, self.panel_evidence().is_some(), self.evidence, payload)
    }

    pub(crate) fn observed_slot(&self) -> SlotObservation {
        self.vision.as_ref().map(|v| v.slot).unwrap_or_default()
    }

    pub fn grab(&mut self, out_bgra: &mut ClientBuffer) -> CaptureStatus {
        let (Some(w), Some(target)) = (&mut self.wgc, self.target) else {
            return CaptureStatus::Error;
        };
        let size = (target.width, target.height);
        let mut pending = false;
        let mut early = None;
        let mut dispatch_failed = false;
        let mut pixels = Pixels::Client;
        let read = |detector: &mut vision::Detector, ctx: &_| {
            let _read = telemetry::span(if detector.request_slot {
                "capture_vision_read_slot_requested"
            } else {
                "capture_vision_read"
            });
            detector.read(ctx).map_err(|error| {
                telemetry::event(Level::Warn, "scene_gpu_read", format_args!("{error}"));
            }).ok()
        };
        let mut pipeline = None;
        // Rotate on a successful transport copy, before rejecting uniform RGB.
        // Whether a worker holds the previous image must not change which
        // canvas the interruption handler sees.
        let status = out_bgra.capture(|dst| w.grab(size, |size| capture_origin(target, size), dst, |dev, ctx, tex, offset| {
            pipeline = telemetry::start();
            let mut view = None;
            if let Some(detector) = &mut self.vision {
                let _dispatch = telemetry::span("capture_vision_submit");
                view = detector.dispatch_client(dev, ctx, tex, offset, size).unwrap_or_else(|error| {
                    dispatch_failed = true;
                    telemetry::event(Level::Warn, "scene_gpu_dispatch", format_args!("{error}"));
                    None
                });
                pending = view.is_some();
                drop(_dispatch);
                // Only wait early on a session-exit page. On other pages
                // submit the full copy before waiting for any GPU results.
                if pending && self.request.can_reduce() {
                    let evidence = read(detector, ctx);
                    early = Some(evidence);
                    pixels = self.request.pixels(evidence);
                }
            }
            if pixels == Pixels::Client { wgc::Readback::Client(view) } else { wgc::Readback::Reduced }
        }));
        if status == CaptureStatus::Error {
            telemetry::count("capture_wgc_transport_error");
        }
        let status = self.recovery.observe(Instant::now(), status);
        // A driver failure observed before the copy must retire the detector
        // even if this client is subsequently rejected as a loading screen.
        if dispatch_failed || matches!(early, Some(None)) {
            self.vision = None;
            self.vision_retry.failed(Instant::now());
        }
        // A flat loading screen proves the transport is alive, but contains
        // no anchors. Do not let it confirm a vote or trigger a device reset.
        if status == CaptureStatus::NewFrame && pixels == Pixels::Client && !has_visual_detail(out_bgra) {
            telemetry::elapsed("capture_pipeline_uniform", pipeline);
            self.invalidate();
            return CaptureStatus::InvalidFrame;
        }
        match status {
            CaptureStatus::NewFrame => {
                self.sequence += 1;
                self.pixels = pixels;
                let evidence = early.unwrap_or_else(|| self.vision.as_mut().filter(|_| pending)
                    .and_then(|detector| read(detector, &w.ctx)));
                if pending && early.is_none() && evidence.is_none() {
                    // Retry only the failed detector. Healthy WGC and independent
                    // map evidence survive. An unsupported shape is not a fault.
                    self.vision = None;
                    self.vision_retry.failed(Instant::now());
                } else if evidence.is_some() {
                    self.vision_retry.reset();
                }
                telemetry::count(match pixels {
                    Pixels::Client => "capture_client",
                    Pixels::Selection | Pixels::EvidenceOnly => "capture_gpu_only",
                });
                let resolved = match pixels {
                    Pixels::Client => {
                        let _refine = telemetry::span(if evidence.is_some() {
                            "capture_vision_refine"
                        } else {
                            "capture_cpu_exit_check"
                        });
                        Evidence::from_client(evidence, out_bgra, size, w.whispers)
                    }
                    Pixels::Selection | Pixels::EvidenceOnly => evidence,
                };
                let Some(resolved) = resolved else {
                    self.invalidate();
                    return CaptureStatus::InvalidFrame;
                };
                self.evidence = resolved;
                telemetry::elapsed(match (evidence.is_some(), w.group) {
                    _ if pixels != Pixels::Client => "capture_pipeline_gpu_only",
                    (false, _) if !pending => "capture_pipeline_vision_skipped",
                    (false, _) => "capture_pipeline_vision_failed",
                    (true, ReadbackGroup::First) => "capture_pipeline_first",
                    (true, ReadbackGroup::Rebuilt) => "capture_pipeline_rebuilt",
                    (true, ReadbackGroup::Steady) => "capture_pipeline_steady",
                }, pipeline);
                (self.width, self.height) = (target.width, target.height);
            }
            CaptureStatus::Unchanged => {}
            CaptureStatus::InvalidFrame => self.invalidate(),
            CaptureStatus::Error => {
                self.wgc = None;
                self.vision = None;
                self.invalidate();
            }
        }
        status
    }
}

// The readback is tightly packed BGRA. Ignore compositor alpha. Stop at the
// first RGB difference, without any dark/bright threshold or special region.
fn has_visual_detail(bgra: &[u8]) -> bool {
    let mut pixels = bgra.chunks_exact(4);
    pixels.next().is_some_and(|first| pixels.any(|p| p[..3] != first[..3]))
}

#[test]
fn wgc_recovery_backs_off_until_a_real_frame_and_allows_static_windows() {
    let now = Instant::now();
    let mut r = Recovery::default();
    for delay in [125, 250, 500, 1000, 2000, 4000, 4000] {
        r.failed(now);
        assert!(!r.ready(now + Duration::from_millis(delay - 1)));
        assert!(r.ready(now + Duration::from_millis(delay)));
        r.started(now);
        assert!(!r.timed_out(now));
        assert!(r.timed_out(now + Duration::from_secs(3)));
    }
    assert!(!Recovery::default().timed_out(now + Duration::from_secs(3600)));
}

#[test]
fn invalid_capture_has_one_deadline_until_a_valid_frame() {
    use CaptureStatus::*;
    let now = Instant::now();
    let mut r = Recovery::default();
    assert_eq!(r.observe(now, InvalidFrame), InvalidFrame);
    let deadline = r.awaiting_first.unwrap();
    assert_eq!(r.observe(deadline - Duration::from_millis(1), InvalidFrame), InvalidFrame);
    assert_eq!(r.observe(deadline, Unchanged), Error);
    assert!(!r.ready(deadline));
    let retry = r.retry_at.unwrap();
    r.started(retry);
    assert_eq!(r.observe(retry + Duration::from_secs(3), InvalidFrame), Error);
    assert_eq!(r.failures, 2);
    let retry = r.retry_at.unwrap();
    r.started(retry);
    assert_eq!(r.observe(retry, NewFrame), NewFrame);
    assert_eq!(r.failures, 0);
    assert_eq!(r.observe(retry + Duration::from_secs(3600), Unchanged), Unchanged);
}
