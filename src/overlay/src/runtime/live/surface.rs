//! Foreground, minimum client size, and guide/window invalidation. Waiting
//! ticks never attach to WGC. A small foreground window can only show a banner.
use super::{Active, Controls, Layer, Live, Surface, Work};
use crate::{
    capture::WindowTarget,
    desktop_session::OverlayState,
    runtime::{Boundary, Display},
    telemetry, update_foreground, Presentation,
};
use std::time::{Duration, Instant};

/// Surface changes invalidate pixel evidence. A move only changes screen
/// coordinates. Reattachment and process exit matter even for the same HWND.
struct WindowChange {
    previous: Option<WindowTarget>,
    foreground: Option<WindowTarget>,
    changed: bool,
    game_exited: bool,
}

impl WindowChange {
    fn observe(
        active: &mut Option<WindowTarget>,
        foreground: Option<WindowTarget>,
        game_exited: bool,
        reattach: bool,
    ) -> Self {
        let previous = *active;
        let changed = update_foreground(active, foreground) || reattach || game_exited;
        Self {
            previous,
            foreground,
            changed,
            game_exited,
        }
    }

    fn capture_target(&self) -> Option<WindowTarget> {
        self.foreground.filter(|target| target.supports_guidance())
    }
}

/// A capture fault invalidates the page before any worker can publish. A
/// selection reset preserves window evidence and an existing retry deadline.
pub(super) enum Invalidation {
    Context { surface_changed: bool },
    Fault,
}

impl Work {
    pub(super) fn invalidate(
        &mut self,
        surface: &mut Surface,
        layer: &mut Layer,
        reason: Invalidation,
    ) {
        self.reset_page(layer);
        self.readers.crafting.clear();
        self.readers.investment.clear();
        self.readers.options.clear();
        self.end_hover();
        match reason {
            Invalidation::Fault => layer.reports.reset(),
            Invalidation::Context { surface_changed } => {
                layer.presented = None;
                surface.observations.reset_context(surface_changed, self.plans.mechanic_tab());
                layer.need_redraw = true;
            }
        }
        layer.presented_feedback = Default::default();
    }

    pub(super) fn end_hover(&mut self) {
        if let Some(trace) = &mut self.affix_trace {
            trace.end_hover();
        }
    }

    fn reset_page(&mut self, layer: &mut Layer) {
        self.page.reset(
            Boundary::Session,
            &mut self.jobs,
            &mut layer.overlay,
            &mut self.pace,
        );
    }
}

impl Live {
    pub(super) fn foreground(&mut self, controls: &Controls) -> Option<Active> {
        let surface = &mut self.surface;
        let layer = &mut self.layer;
        let (foreground, game_exited) = self.windows.poll_foreground();
        if game_exited {
            surface.game_window = None;
            surface.observations = Default::default();
            surface.capturer.detach();
        }
        let reattach = std::mem::take(&mut layer.presentation.reattach);
        if reattach {
            surface.capturer.detach();
        }
        let window = WindowChange::observe(
            &mut surface.active_target,
            foreground,
            game_exited,
            reattach,
        );
        if window.changed { self.usage.reset(); }
        let capture_target = window.capture_target();
        // Start timing only after verifying a supported foreground client.
        // A repeated focus change revokes the old measurement as well as the
        // old marks. Never include desktop/background time in the interval.
        if !controls.visible || capture_target.is_none() || controls.reset_context {
            layer.first_submit = None;
        }
        if window.changed && controls.visible {
            if let Some(target) = capture_target {
                let name = if window.previous.is_none() && surface.game_window == Some(target.hwnd) {
                    "hud_return_to_submit"
                } else {
                    "hud_attach_to_submit"
                };
                layer.first_submit = telemetry::start().map(|start| (name, start));
            }
        }
        // Losing focus alone is reversible. Retain the warm display and OCR
        // caches across Alt+Tab, but retire obsolete full-size allocations
        // on process exit or before switching to the small-client notice.
        if game_exited || (window.changed && foreground.is_some() && capture_target.is_none()) {
            layer.overlay.release_surfaces();
        }
        let key = if capture_target.is_some() && self.guide.home().is_some() {
            controls.settings.snapshot_key
        } else { 0 };
        let requested = layer.overlay.snapshot_requested.take();
        if !layer.overlay.set_snapshot_key(key) {
            layer.reports.notify("诊断快捷键已被占用，请在设置中更换");
        }
        let snapshot = match snapshot_request(
            requested, &mut surface.snapshot_wait, key, window.changed || controls.reset_context,
        ) {
            Ok(new) => new,
            Err(notice) => {
                layer.reports.notify(notice);
                false
            }
        };
        if window.changed {
            surface.epoch += 1;
            surface.failed = false;
            layer.reports.reset();
            if let Some(target) = foreground {
                surface.game_window = Some(target.hwnd);
            }
            surface.pixels = Default::default();
            layer.presentation = Presentation::default();
        }
        if controls.reset_context || window.changed {
            self.work.invalidate(
                surface,
                layer,
                Invalidation::Context {
                    surface_changed: window.changed,
                },
            );
        }
        // Visibility here is the explicit guide/target gate, independent
        // of transient capture, page, pointer and foreground changes.
        #[cfg(feature = "ocr-gpu")]
        if game_exited || !controls.visible || !controls.has_affix_targets {
            self.work.jobs.cards.release_gpu();
        }
        if let Some(target) = capture_target {
            return Some(Active {
                target,
                snapshot,
                game_exited,
            });
        }
        self.waiting(controls, window);
        None
    }

    fn waiting(&mut self, controls: &Controls, window: WindowChange) {
        let WindowChange {
            previous: previous_target,
            foreground,
            changed: surface_changed,
            game_exited,
        } = window;
        let surface = &mut self.surface;
        let layer = &mut self.layer;
        layer.poll_reports(Instant::now(), false);
        if surface_changed {
            surface.capturer.detach();
        }
        let state = if let Some(window) = foreground {
            // A small window is still the game. Never submit its pixels to
            // a detector or reuse a match after an unobserved interval.
            if surface_changed {
                // The surface reset retired all page evidence. Do not sample
                // below the minimum height.
                layer.overlay.update_target_card(
                    self.guide.desktop_dir.as_deref(),
                    self.guide.revision,
                    None,
                );
            }
            let paused = OverlayState::ResolutionTooLow;
            if !controls.visible {
                layer.overlay.set_window_active(false);
            } else if (layer.need_redraw || previous_target != foreground)
                && layer.presentation.ready(Instant::now())
            {
                // Draw only the notice, once per position or visibility change.
                layer.overlay.boss_notice = None;
                layer.overlay.report_notice = Some(paused.label());
                let banner = WindowTarget {
                    width: window.width.min(512),
                    height: window.height.min(64),
                    ..window
                };
                let submitted = layer.overlay.render_if(
                    &self.guide.build,
                    banner,
                    None,
                    &Display::default(),
                    || {
                        layer
                            .presentation
                            .authorize(window, self.windows.foreground())
                    },
                );
                layer.overlay.report_notice = None;
                layer.presentation.record(submitted, Instant::now());
                if !submitted {
                    layer.overlay.set_window_active(false);
                }
                layer.need_redraw = !submitted;
            }
            paused
        } else {
            OverlayState::WaitingGame
        };
        let issue = self
            .work
            .jobs
            .cards
            .issue()
            .filter(|_| controls.has_affix_targets && foreground.is_none());
        self.guide.publish(
            layer,
            state,
            game_exited,
            issue,
        );
        telemetry::count("waiting_game_tick");
        telemetry::count(match (foreground, surface.game_window) {
            (Some(_), _) => "waiting_small_client",
            (None, Some(_)) => "waiting_game_background",
            (None, None) => "waiting_game_unseen",
        });
        let mut timeout = self.guide.desktop.as_ref()
            .map_or(Duration::from_millis(120), |desktop| desktop.until_poll());
        // A client can resize without losing foreground. Preserve the
        // previous recovery cadence for the small-client notice.
        if foreground.is_some() {
            timeout = timeout.min(Duration::from_millis(60));
        }
        self.windows.wait_for_change(timeout);
    }
}

fn snapshot_request(
    requested: Option<u8>,
    pending: &mut Option<(Instant, u8)>,
    key: u8,
    reset: bool,
) -> Result<bool, &'static str> {
    let Some(source) = requested.or_else(|| pending.map(|(_, k)| k)) else {
        return Ok(false);
    };
    if reset || key == 0 || key != source {
        *pending = None;
        return Err("诊断已取消，请返回游戏后重新截图");
    }
    if requested.is_some() {
        *pending = None;
        return Ok(true);
    }
    if pending.is_some_and(|(until, _)| Instant::now() >= until) {
        *pending = None;
        return Err("未收到新的完整游戏画面，请稍后重试");
    }
    Ok(false)
}

#[test]
fn a_diagnostic_request_cannot_follow_a_new_surface_or_hotkey() {
    let mut pending = None;
    assert!(snapshot_request(Some(7), &mut pending, 7, false).unwrap());
    for (key, reset) in [(0, false), (6, false), (7, true)] {
        assert!(snapshot_request(Some(7), &mut pending, key, reset).is_err());
        pending = Some((Instant::now(), 7));
        assert!(snapshot_request(None, &mut pending, key, reset).is_err());
        assert!(pending.is_none());
    }
    pending = Some((Instant::now(), 7));
    assert!(snapshot_request(None, &mut pending, 7, false).is_err());
    assert!(!snapshot_request(None, &mut pending, 7, false).unwrap());
}

#[test]
fn only_supported_foreground_clients_can_be_sampled() {
    let target = |height| WindowTarget {
        hwnd: Default::default(),
        left: -1920,
        top: 0,
        width: 1920,
        height,
    };
    for (client, supported) in [
        (None, false),
        (Some(target(1079)), false),
        (Some(target(1080)), true),
        (Some(target(1440)), true),
    ] {
        let mut active = Some(target(1080));
        let window = WindowChange::observe(&mut active, client, false, false);
        assert_eq!(window.capture_target().is_some(), supported);
        assert_eq!(window.changed, client != window.previous);
        assert_eq!(active, client);
    }
    let mut active = Some(target(1080));
    let moved = Some(WindowTarget {
        left: 0,
        ..target(1080)
    });
    let window = WindowChange::observe(&mut active, moved, false, false);
    assert_eq!(window.capture_target(), moved);
    assert!(!window.changed);
    assert!(WindowChange::observe(&mut active, moved, false, true).changed);
    assert!(WindowChange::observe(&mut active, moved, true, false).changed);
}
