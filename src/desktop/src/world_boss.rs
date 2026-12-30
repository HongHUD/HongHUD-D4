use super::{atomic, ui};
#[path = "../../shared/boss_notice.rs"]
mod boss_notice;
use boss_notice::{next_spawn, BossNotice, PERIOD};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use wry::WebView;

#[derive(Serialize, Deserialize, Clone, Copy)]
pub(super) struct Settings {
    lead: u8,
    sound: bool,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    notified: i64,
}

#[derive(Deserialize)]
pub(super) enum Command {
    #[serde(skip)]
    Ready,
    #[serde(rename = "preview")]
    Preview,
    #[serde(untagged)]
    Save(Settings),
}

impl Settings {
    fn valid(&self) -> bool {
        matches!(self.lead, 0 | 1 | 5 | 10 | 15 | 30 | 60)
    }

    fn notice(&mut self, now: i64) -> (Option<i64>, bool) {
        if self.lead == 0 {
            return (None, false);
        }
        let next = next_spawn(now);
        let target = if now - (next - PERIOD) < 60 {
            next - PERIOD
        } else if next - now <= i64::from(self.lead) * 60 {
            next
        } else {
            return (None, false);
        };
        let first = self.notified != target;
        self.notified = target;
        (Some(target), first)
    }
}

#[link(name = "user32")]
extern "system" {
    fn MessageBeep(kind: u32) -> i32;
}

pub struct Timer {
    settings: Settings,
    path: PathBuf,
    session: PathBuf,
    preview_until: i64,
    last_notice: Option<BossNotice>,
    last_tick: Option<i64>,
    ready: bool,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

impl Timer {
    pub fn new(home: &Path) -> Self {
        let path = home.join("world-boss.json");
        let settings = fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<Settings>(&raw).ok())
            .filter(Settings::valid)
            .unwrap_or(Settings {
                lead: 5,
                sound: false,
                pinned: true,
                notified: 0,
            });
        let session = home.join("session/boss.json");
        let _ = fs::remove_file(&session);
        Self {
            settings,
            path,
            session,
            preview_until: 0,
            last_notice: None,
            last_tick: None,
            ready: false,
        }
    }

    pub fn command(&mut self, panel: &WebView, cmd: Command) {
        let mut error = false;
        match cmd {
            Command::Ready => self.ready = true,
            Command::Preview => {
                self.preview_until = now() + 10;
                self.chime();
            }
            Command::Save(mut settings) => {
                if !settings.valid() {
                    return;
                }
                settings.notified = self.settings.notified;
                if atomic(&self.path, &json!(settings)).is_ok() {
                    self.settings = settings;
                    self.preview_until = 0;
                } else {
                    error = true;
                }
            }
        }
        ui(
            panel,
            &format!(
                "bossSettings({}, {}, {}, {})",
                self.settings.lead, self.settings.sound, error, self.settings.pinned
            ),
        );
        self.last_tick = None;
        self.tick(panel);
    }

    fn chime(&self) {
        if self.settings.sound {
            // MB_ICONASTERISK uses the user's Windows sound scheme without changing focus.
            unsafe {
                MessageBeep(0x40);
            }
        }
    }

    pub fn tick(&mut self, panel: &WebView) {
        let now = now();
        if !self.ready || self.last_tick == Some(now) {
            return;
        }
        self.last_tick = Some(now);
        let (target, first) = self.settings.notice(now);
        if first {
            self.chime();
            let _ = atomic(&self.path, &json!(self.settings));
        }
        let preview = now < self.preview_until && self.preview_until - now <= 10;
        let next = next_spawn(now);
        let notice = (preview || target.is_some() || self.settings.pinned).then_some(BossNotice {
            preview_until: preview.then_some(self.preview_until),
            target,
            pinned_next: self.settings.pinned.then_some(next),
        });
        if notice != self.last_notice && atomic(&self.session, &json!(notice)).is_ok() {
            self.last_notice = notice;
        }
        ui(
            panel,
            &format!(
                "bossTick({now},{next},{PERIOD},{},{preview})",
                json!(target)
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use boss_notice::ANCHOR;

    #[test]
    fn regular_rotation_and_the_spawn_minute_use_separate_boundaries() {
        let mut settings = Settings {
            lead: 5,
            sound: false,
            pinned: true,
            notified: 0,
        };
        for spawn in [ANCHOR - PERIOD, ANCHOR, ANCHOR + 98 * PERIOD] {
            assert_eq!(settings.notice(spawn - 301), (None, false));
            assert_eq!(settings.notice(spawn - 300), (Some(spawn), true));
            assert_eq!(settings.notice(spawn - 1), (Some(spawn), false));
            assert_eq!(next_spawn(spawn - 1), spawn);
            for elapsed in [0, 1, 59] {
                assert_eq!(next_spawn(spawn + elapsed), spawn + PERIOD);
                assert_eq!(settings.notice(spawn + elapsed), (Some(spawn), false));
            }
            assert_eq!(settings.notice(spawn + 60), (None, false));
        }
    }
    #[test]
    fn rotation_uses_utc_on_both_sides_of_anchor() {
        assert_eq!(next_spawn(ANCHOR - 1), ANCHOR);
        assert_eq!(next_spawn(ANCHOR), ANCHOR + PERIOD);
        assert_eq!(next_spawn(ANCHOR + 2 * PERIOD - 1), ANCHOR + 2 * PERIOD);
        assert_eq!(next_spawn(ANCHOR - PERIOD - 1), ANCHOR - PERIOD);
    }
    #[test]
    fn hour_reminder_is_independent_of_the_pinned_countdown() {
        let mut s: Settings = serde_json::from_str(r#"{"lead":60,"sound":true}"#).unwrap();
        assert!(s.valid() && !s.pinned);
        s.pinned = true;
        assert_eq!(s.notice(ANCHOR - 3601), (None, false));
        assert_eq!(s.notice(ANCHOR - 3600), (Some(ANCHOR), true));
        assert_eq!(s.notice(ANCHOR), (Some(ANCHOR), false));
        assert_eq!(next_spawn(ANCHOR), ANCHOR + PERIOD);
        s.lead = 0;
        assert_eq!(s.notice(ANCHOR + PERIOD - 1), (None, false));
    }

    #[test]
    fn reminder_catches_resume_once_and_never_replays_on_restart() {
        let mut s = Settings {
            lead: 5,
            sound: true,
            pinned: false,
            notified: 0,
        };
        assert_eq!(s.notice(ANCHOR - 301), (None, false));
        assert_eq!(s.notice(ANCHOR - 300), (Some(ANCHOR), true));
        let mut saved: Settings = serde_json::from_value(json!(s)).unwrap();
        assert_eq!(saved.notice(ANCHOR - 1), (Some(ANCHOR), false));
        assert_eq!(saved.notice(ANCHOR), (Some(ANCHOR), false));
        assert_eq!(saved.notice(ANCHOR + 60), (None, false));
        assert_eq!(
            saved.notice(ANCHOR + PERIOD - 15),
            (Some(ANCHOR + PERIOD), true)
        );
        saved.lead = 0;
        assert_eq!(saved.notice(ANCHOR + PERIOD), (None, false));
        saved.lead = 45;
        assert!(!saved.valid());
    }
}
