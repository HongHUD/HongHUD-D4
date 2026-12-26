//! Input only wakes capture. A button, a connected pad or a parked mouse
//! cannot authorize an overlay target.
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, SyncSender},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::Win32::UI::Input::{
    KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
    XboxController::*,
};

#[derive(Default, PartialEq, Eq)]
struct Controls {
    buttons: u16,
    triggers: [bool; 2],
    sticks: [(i8, i8); 2],
}

impl Controls {
    fn read(pad: XINPUT_GAMEPAD) -> Self {
        let axis = |value: i16, dead: u16| {
            if value.unsigned_abs() > dead {
                value.signum() as i8
            } else {
                0
            }
        };
        let stick = |x, y, dead| (axis(x, dead), axis(y, dead));
        Self {
            buttons: pad.wButtons.0,
            triggers: [pad.bLeftTrigger, pad.bRightTrigger]
                .map(|v| u16::from(v) > XINPUT_GAMEPAD_TRIGGER_THRESHOLD.0),
            sticks: [
                stick(
                    pad.sThumbLX,
                    pad.sThumbLY,
                    XINPUT_GAMEPAD_LEFT_THUMB_DEADZONE.0,
                ),
                stick(
                    pad.sThumbRX,
                    pad.sThumbRY,
                    XINPUT_GAMEPAD_RIGHT_THUMB_DEADZONE.0,
                ),
            ],
        }
    }
}

// Disconnected slots can take much longer to query than a frame. Keep
// discovery off the render thread and never queue a backlog of polls.
pub(crate) struct InputWake {
    poll: SyncSender<()>,
    changed: Arc<AtomicBool>,
    next: Instant,
    desktop: Option<u32>,
}

impl InputWake {
    pub(crate) fn new() -> Self {
        let (poll, requests) = sync_channel(1);
        let changed = Arc::new(AtomicBool::new(false));
        let signal = changed.clone();
        let _ = std::thread::Builder::new()
            .name("xinput".into())
            .spawn(move || {
                let mut slots: [Option<Controls>; 4] = Default::default();
                let mut discover = Instant::now();
                while requests.recv().is_ok() {
                    let now = Instant::now();
                    let probe = now >= discover;
                    if probe {
                        discover = now + Duration::from_secs(2);
                    }
                    for (i, slot) in slots.iter_mut().enumerate() {
                        if slot.is_none() && !probe {
                            continue;
                        }
                        let mut state = XINPUT_STATE::default();
                        if unsafe { XInputGetState(i as u32, &mut state) } != 0 {
                            *slot = None;
                            continue;
                        }
                        let controls = Controls::read(state.Gamepad);
                        if slot
                            .as_ref()
                            .map_or_else(|| controls != Controls::default(), |old| old != &controls)
                        {
                            signal.store(true, Ordering::Release);
                        }
                        *slot = Some(controls);
                    }
                }
            });
        Self {
            poll,
            changed,
            next: Instant::now(),
            desktop: None,
        }
    }

    pub(crate) fn activity(&mut self, now: Instant, watch_desktop: bool) -> bool {
        let mut wake = self.changed.swap(false, Ordering::AcqRel);
        if now >= self.next {
            self.next = now + Duration::from_millis(16);
            let _ = self.poll.try_send(());
            // While the pointer is suppressed, even a keyboard-only return
            // should be noticed. No keys or coordinates are recorded.
            if watch_desktop {
                let mut info = LASTINPUTINFO {
                    cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
                    ..Default::default()
                };
                if unsafe { GetLastInputInfo(&mut info) }.as_bool() {
                    wake |= self
                        .desktop
                        .replace(info.dwTime)
                        .is_some_and(|last| last != info.dwTime);
                }
            } else {
                self.desktop = None;
            }
        }
        wake
    }
}

#[test]
fn xinput_activity_excludes_drift_and_packet_noise() {
    let mut pad = XINPUT_GAMEPAD::default();
    pad.sThumbLX = XINPUT_GAMEPAD_LEFT_THUMB_DEADZONE.0 as i16;
    pad.bLeftTrigger = XINPUT_GAMEPAD_TRIGGER_THRESHOLD.0 as u8;
    assert!(Controls::read(pad) == Controls::default());
    pad.sThumbLX += 1;
    let right = Controls::read(pad);
    pad.sThumbLX = i16::MAX;
    assert!(Controls::read(pad) == right);
    pad.sThumbLX = i16::MIN;
    assert!(Controls::read(pad) != right);
    pad.sThumbLX = 0;
    pad.bLeftTrigger += 1;
    assert!(Controls::read(pad) != Controls::default());
    pad.bLeftTrigger = 0;
    pad.wButtons = XINPUT_GAMEPAD_LEFT_SHOULDER;
    assert!(Controls::read(pad) != Controls::default());
}
