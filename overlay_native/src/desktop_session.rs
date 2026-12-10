use crate::affix::AffixStyle;
use crate::build_data::BuildData;
use crate::telemetry::{self, Level};
use serde::{Deserialize, Serialize};
use std::{fs, io};
use std::path::PathBuf;
use std::time::{Duration, Instant};

include!("../../scripts/overlay_states.rs");

macro_rules! status_enum {
    ($($state:ident => $wire:literal, $tone:literal, $label:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
        pub enum OverlayState {
            $(#[serde(rename = $wire)] $state),*
        }

        impl OverlayState {
            pub fn id(self) -> &'static str {
                match self { $(Self::$state => $wire),* }
            }
        }

        #[cfg(test)]
        const STATE_IDS: &[(OverlayState, &str)] = &[$((OverlayState::$state, $wire)),*];
    };
}

overlay_states!(status_enum);

#[derive(Deserialize)]
pub struct Selection {
    pub revision: u64,
    pub build_key: String,
    pub build: BuildData,
    pub variant: usize,
    pub visible: bool,
    #[serde(default)]
    pub affix_style: AffixStyle,
}

#[derive(PartialEq, Eq, Serialize)]
pub struct DesktopStatus {
    pub revision: u64,
    pub bd: String,
    pub variant: usize,
    pub visible: bool,
    pub state: OverlayState,
    pub game_class: Option<&'static str>,
    pub error: Option<String>,
    pub affix_issue: Option<&'static str>,
}

#[derive(PartialEq, Eq, Serialize)]
struct Snapshot {
    #[serde(flatten)]
    current: DesktopStatus,
    last_match: Option<OverlayState>,
    last_problem: Option<String>,
}

impl Snapshot {
    fn next(current: DesktopStatus, previous: Option<&Self>) -> Self {
        let previous = previous.filter(|old| old.current.revision == current.revision
            && old.current.variant == current.variant && old.current.bd == current.bd);
        let recognized = current.visible && current.error.is_none()
            && matches!(current.state, OverlayState::Affixes | OverlayState::Locked | OverlayState::ParagonLocked);
        let last_match = if recognized { Some(current.state) } else { previous.and_then(|s| s.last_match) };
        let last_problem = if current.state == OverlayState::WaitingGame || !current.visible {
            previous.and_then(|s| s.last_problem.clone())
        } else {
            current.error.as_deref().or(current.affix_issue).or(match current.state {
                OverlayState::CaptureError => Some("画面捕获失败，请检查游戏显示模式"),
                OverlayState::ClassMismatch => Some("游戏职业与配装不符，请切换角色或配装"),
                OverlayState::WaitingParagonClass => Some("尚未确认职业，打开角色面板后再回到巅峰盘"),
                OverlayState::WaitingParagon => Some("巅峰盘定位中，可缩小视野露出盘边或接门"),
                OverlayState::WaitingTree => Some("技能树正在定位"),
                OverlayState::WaitingEquipment => Some("装备页等待悬停装备"),
                _ => None,
            }).map(str::to_owned)
        };
        Self { current, last_match, last_problem }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: OverlayState) -> DesktopStatus {
        DesktopStatus { revision: 1, bd: "25BM".into(), variant: 1, visible: true,
            state, game_class: None, error: None, affix_issue: None }
    }

    #[test]
    fn protocol_serializes_the_shared_state_ids() {
        for &(state, id) in STATE_IDS {
            let snapshot = Snapshot::next(status(state), None);
            let json = serde_json::to_value(snapshot).unwrap();
            assert_eq!(json["state"], id);
            assert_eq!(json["last_match"].as_str(), match state {
                OverlayState::Affixes | OverlayState::Locked | OverlayState::ParagonLocked => Some(id),
                _ => None,
            });
        }
    }

    #[test]
    fn background_retains_results_only_for_the_current_plan() {
        let matched = Snapshot::next(status(OverlayState::Locked), None);
        let error = Snapshot::next(status(OverlayState::CaptureError), Some(&matched));
        let background = Snapshot::next(status(OverlayState::WaitingGame), Some(&error));
        assert_eq!(background.last_match, Some(OverlayState::Locked));
        assert!(background.last_problem.is_some());
        let recovered = Snapshot::next(status(OverlayState::ParagonLocked), Some(&background));
        assert_eq!(recovered.last_match, Some(OverlayState::ParagonLocked));
        assert!(recovered.last_problem.is_none());
        for changed in [
            DesktopStatus { variant: 0, ..status(OverlayState::WaitingGame) },
            DesktopStatus { revision: 2, ..status(OverlayState::WaitingGame) },
        ] {
            let next = Snapshot::next(changed, Some(&background));
            assert!(next.last_match.is_none() && next.last_problem.is_none());
        }
        let hidden = Snapshot::next(DesktopStatus { visible: false, ..status(OverlayState::Locked) }, None);
        assert!(hidden.last_match.is_none());
    }
}

pub struct DesktopSession {
    pub stopping: bool,
    dir: PathBuf,
    selection_modified: Option<std::time::SystemTime>,
    next_poll: Instant,
    last_status: Option<Snapshot>,
}

impl DesktopSession {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            stopping: false,
            selection_modified: None,
            next_poll: Instant::now(),
            last_status: None,
        }
    }

    pub fn poll(&mut self) -> Option<Selection> {
        let now = Instant::now();
        if now < self.next_poll {
            return None;
        }
        self.next_poll = now + Duration::from_millis(120);
        self.stopping = self.dir.join("stop").exists();
        if self.stopping {
            return None;
        }
        match self.read_selection() {
            Ok(selection) => selection,
            Err(error) => {
                telemetry::event(Level::Error, "overlay_selection_read_failed", error);
                None
            }
        }
    }

    fn read_selection(&mut self) -> io::Result<Option<Selection>> {
        let path = self.dir.join("selection.json");
        let modified = fs::metadata(&path)?.modified()?;
        if self.selection_modified == Some(modified) {
            return Ok(None);
        }
        let selection = serde_json::from_slice(&fs::read(path)?)?;
        self.selection_modified = Some(modified);
        Ok(Some(selection))
    }

    pub fn publish(&mut self, status: DesktopStatus) {
        if self.last_status.as_ref().is_some_and(|old| old.current == status) {
            return;
        }
        let status = Snapshot::next(status, self.last_status.as_ref());
        let Ok(data) = serde_json::to_vec(&status) else {
            return;
        };
        let pending = self.dir.join("status.tmp");
        match fs::write(&pending, data).and_then(|()| fs::rename(&pending, self.dir.join("status.json"))) {
            Ok(()) => self.last_status = Some(status),
            Err(error) => {
                telemetry::event(Level::Warn, "overlay_status_write_failed", error);
            }
        }
    }
}
