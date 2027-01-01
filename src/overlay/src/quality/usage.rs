//! Foreground use is sampled in one-second observations. Exposures are
//! transitions of a committed indication, not frames, clicks or distinct items.
use super::{increment, Quality, COUNTERS};
use crate::{capture::ScreenCapturer, desktop_session::OverlayState, scene::PanelInput};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::FILETIME,
    System::Threading::{GetCurrentProcess, GetProcessTimes},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Feature {
    Gear,
    Skills,
    Paragon,
    Warplan,
    Mercenary,
    Temper,
    Mechanic,
    Talisman,
}

fn feature(state: OverlayState, presented: bool) -> Option<Feature> {
    use OverlayState::*;
    if !presented {
        return None;
    }
    Some(match state {
        Affixes => Feature::Gear,
        Locked | AssignmentTargets | ArsenalTarget => Feature::Skills,
        ParagonLocked => Feature::Paragon,
        WarplanTargets => Feature::Warplan,
        MercenaryTargets => Feature::Mercenary,
        TemperCandidates => Feature::Temper,
        ExpertiseTarget | SoulShardTarget => Feature::Mechanic,
        TalismanTargets => Feature::Talisman,
        _ => return None,
    })
}

#[derive(Default)]
pub(crate) struct Meter {
    generation: Option<u64>,
    previous: Option<Instant>,
    fraction: Duration,
    shown: Option<Feature>,
    map: bool,
    render_fault: bool,
    next_perf: Option<Instant>,
    cpu: Option<(Instant, u64)>,
}

impl Meter {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn begin(&mut self, reset: bool) {
        let generation = COUNTERS.ticket();
        if self.generation != generation || reset {
            self.reset();
            self.generation = generation;
        }
    }

    fn elapsed_sample(&mut self, now: Instant) -> bool {
        let Some(previous) = self.previous.replace(now) else {
            return false;
        };
        let elapsed = now.saturating_duration_since(previous);
        if elapsed > Duration::from_secs(2) {
            self.fraction = Duration::ZERO;
            self.cpu = None;
            self.shown = None;
            self.map = false;
            self.render_fault = false;
            return false;
        }
        self.fraction += elapsed;
        if self.fraction < Duration::from_secs(1) {
            return false;
        }
        // Never fan out one late observation into multiple artificial samples.
        self.fraction = self
            .fraction
            .saturating_sub(Duration::from_secs(1))
            .min(Duration::from_millis(999));
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn observe(
        &mut self,
        now: Instant,
        width: usize,
        height: usize,
        input: PanelInput,
        state: OverlayState,
        presented: bool,
        map: bool,
        capture: &ScreenCapturer,
    ) {
        let Some(ticket) = self.generation else {
            return;
        };
        if COUNTERS.ticket() != Some(ticket) {
            self.reset();
            return;
        }
        let sample = self.elapsed_sample(now);
        let current = feature(state, presented);
        let fault = state == OverlayState::RenderError;
        let transition = self.shown != current || self.map != map || self.render_fault != fault;
        if !sample && !transition {
            return;
        }
        if sample && self.next_perf.is_none_or(|deadline| now >= deadline) {
            self.next_perf = Some(now + Duration::from_secs(30));
            let cpu = self.cpu_load(now);
            let working = crate::working_set_mb();
            let video = capture.local_video_bytes();
            COUNTERS.add(ticket, |s| {
                if let Some(cpu) = cpu {
                    increment(if cpu < 5. {
                        &mut s.cpu_lt5
                    } else if cpu < 20. {
                        &mut s.cpu_5_20
                    } else if cpu < 50. {
                        &mut s.cpu_20_50
                    } else {
                        &mut s.cpu_50_plus
                    });
                }
                if working > 0. {
                    increment(match working as u64 {
                        0..128 => &mut s.mem_lt128,
                        128..256 => &mut s.mem_128_256,
                        256..512 => &mut s.mem_256_512,
                        _ => &mut s.mem_512_plus,
                    });
                }
                if let Some(bytes) = video {
                    increment(match bytes / (1024 * 1024) {
                        0..128 => &mut s.gpu_lt128,
                        128..256 => &mut s.gpu_128_256,
                        256..512 => &mut s.gpu_256_512,
                        _ => &mut s.gpu_512_plus,
                    });
                }
            });
        }
        COUNTERS.add(ticket, |s| {
            self.exposure(s, current, map, fault);
            if sample {
                foreground(s, width, height, input, state, current.is_some() || map);
            }
        });
    }

    fn exposure(&mut self, s: &mut Quality, current: Option<Feature>, map: bool, fault: bool) {
        if current != self.shown {
            if let Some(f) = current {
                increment(match f {
                    Feature::Gear => &mut s.show_gear,
                    Feature::Skills => &mut s.show_skills,
                    Feature::Paragon => &mut s.show_paragon,
                    Feature::Warplan => &mut s.show_warplan,
                    Feature::Mercenary => &mut s.show_mercenary,
                    Feature::Temper => &mut s.show_temper,
                    Feature::Mechanic => &mut s.show_mechanic,
                    Feature::Talisman => &mut s.show_talisman,
                });
            }
            self.shown = current;
        }
        if map && !self.map {
            increment(&mut s.show_hellwyrm);
        }
        if fault && !self.render_fault {
            increment(&mut s.render_failed);
        }
        self.map = map;
        self.render_fault = fault;
    }

    // Percent of ONE logical core consumed by this process, not whole-system load.
    fn cpu_load(&mut self, now: Instant) -> Option<f64> {
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        }
        .ok()?;
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        let total = ticks(kernel) + ticks(user);
        let (last, before) = self.cpu.replace((now, total))?;
        let seconds = now.saturating_duration_since(last).as_secs_f64();
        if !(20.0..=35.0).contains(&seconds) {
            return None;
        }
        Some(total.checked_sub(before)? as f64 / (100_000. * seconds))
    }
}

fn foreground(
    s: &mut Quality,
    width: usize,
    height: usize,
    input: PanelInput,
    state: OverlayState,
    shown: bool,
) {
    use OverlayState::*;
    if height < 1080 {
        return;
    }
    increment(&mut s.foreground_seconds);
    increment(match height {
        1080..1440 => &mut s.height_1080,
        1440..2160 => &mut s.height_1440,
        _ => &mut s.height_2160,
    });
    let ratio = width as f64 / height as f64;
    increment(if ratio >= 2.0 {
        &mut s.aspect_wide
    } else if (1.7..1.9).contains(&ratio) {
        &mut s.aspect_standard
    } else {
        &mut s.aspect_other
    });
    increment(match input {
        PanelInput::KeyboardMouse => &mut s.input_keyboard,
        PanelInput::Xbox => &mut s.input_controller,
        PanelInput::Uncertain => &mut s.input_unknown,
        PanelInput::Outside => &mut s.input_outside,
    });
    if shown {
        increment(&mut s.shown_seconds);
    }
    // Mutually exclusive sampled UI states; there is no ground-truth label in the live client.
    match state {
        Affixes if shown => increment(&mut s.gear_hit),
        NoAffixMatch => increment(&mut s.gear_miss),
        NoAffixTarget => increment(&mut s.gear_no_target),
        EquipmentUnknown => increment(&mut s.gear_unknown),
        ReadingEquipment => increment(&mut s.gear_reading),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_are_not_frames_and_a_stall_is_not_activity() {
        let mut meter = Meter::default();
        let mut totals = Quality::default();
        let t = Instant::now();
        assert!(!meter.elapsed_sample(t));
        assert!(!meter.elapsed_sample(t + Duration::from_millis(550)));
        assert!(meter.elapsed_sample(t + Duration::from_millis(1100)));
        for _ in 0..10 {
            meter.exposure(&mut totals, Some(Feature::Gear), true, false);
        }
        assert_eq!((totals.show_gear, totals.show_hellwyrm), (1, 1));
        assert!(!meter.elapsed_sample(t + Duration::from_secs(15)));
        meter.exposure(&mut totals, Some(Feature::Gear), false, false);
        assert_eq!(totals.show_gear, 2);
        meter.exposure(&mut totals, None, false, true);
        meter.exposure(&mut totals, None, false, true);
        assert_eq!(totals.render_failed, 1);
        assert_eq!(feature(OverlayState::Affixes, false), None);
        assert_eq!(
            feature(OverlayState::ParagonLocked, true),
            Some(Feature::Paragon)
        );
    }

    #[test]
    fn input_and_size_buckets_partition_only_supported_observations() {
        use PanelInput::*;
        let mut s = Quality::default();
        for (w, h, input) in [
            (1920, 1079, Outside),
            (1920, 1080, KeyboardMouse),
            (3440, 1440, Xbox),
            (3840, 2160, Uncertain),
            (1920, 1200, Outside),
        ] {
            foreground(&mut s, w, h, input, OverlayState::NoAffixTarget, false);
        }
        assert_eq!(
            (
                s.foreground_seconds,
                s.height_1080,
                s.height_1440,
                s.height_2160
            ),
            (4, 2, 1, 1)
        );
        assert_eq!(
            (s.aspect_standard, s.aspect_wide, s.aspect_other),
            (2, 1, 1)
        );
        assert_eq!(
            (
                s.input_controller,
                s.input_keyboard,
                s.input_unknown,
                s.input_outside
            ),
            (1, 1, 1, 1)
        );
        assert_eq!((s.gear_no_target, s.gear_unknown, s.gear_hit), (4, 0, 0));
    }
}
