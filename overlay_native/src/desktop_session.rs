use crate::affix::AffixStyle;
use crate::build_data::BuildData;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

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
    pub state: &'static str,
    pub game_class: Option<&'static str>,
    pub error: Option<String>,
    pub affix_issue: Option<&'static str>,
}

#[derive(PartialEq, Eq, Serialize)]
struct Snapshot {
    #[serde(flatten)]
    current: DesktopStatus,
    last_match: Option<&'static str>,
    last_problem: Option<String>,
}

impl Snapshot {
    fn next(current: DesktopStatus, previous: Option<&Self>) -> Self {
        let previous = previous.filter(|old| old.current.revision == current.revision
            && old.current.variant == current.variant && old.current.bd == current.bd);
        let recognized = current.visible && current.error.is_none()
            && matches!(current.state, "affixes" | "locked" | "paragon_locked");
        let last_match = if recognized { Some(current.state) } else { previous.and_then(|s| s.last_match) };
        let last_problem = if current.state == "waiting_game" || !current.visible {
            previous.and_then(|s| s.last_problem.clone())
        } else {
            current.error.as_deref().or(current.affix_issue).or(match current.state {
                "capture_error" => Some("画面捕获失败，请检查游戏显示模式"),
                "class_mismatch" => Some("游戏职业与配装不符，请切换角色或配装"),
                "waiting_paragon_class" => Some("尚未确认职业，打开角色面板后再回到巅峰盘"),
                "waiting_paragon" => Some("巅峰盘定位中，可缩小视野露出盘边或接门"),
                "waiting_tree" => Some("技能树正在定位"),
                "waiting_equipment" => Some("装备页等待悬停装备"),
                _ => None,
            }).map(str::to_owned)
        };
        Self { current, last_match, last_problem }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: &'static str) -> DesktopStatus {
        DesktopStatus { revision: 1, bd: "25BM".into(), variant: 1, visible: true,
            state, game_class: None, error: None, affix_issue: None }
    }

    #[test]
    fn background_retains_results_only_for_the_current_plan() {
        let matched = Snapshot::next(status("locked"), None);
        let error = Snapshot::next(status("capture_error"), Some(&matched));
        let background = Snapshot::next(status("waiting_game"), Some(&error));
        assert_eq!(background.last_match, Some("locked"));
        assert!(background.last_problem.is_some());
        let recovered = Snapshot::next(status("paragon_locked"), Some(&background));
        assert_eq!(recovered.last_match, Some("paragon_locked"));
        assert!(recovered.last_problem.is_none());
        for changed in [
            DesktopStatus { variant: 0, ..status("waiting_game") },
            DesktopStatus { revision: 2, ..status("waiting_game") },
        ] {
            let next = Snapshot::next(changed, Some(&background));
            assert!(next.last_match.is_none() && next.last_problem.is_none());
        }
        let hidden = Snapshot::next(DesktopStatus { visible: false, ..status("locked") }, None);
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
        let path = self.dir.join("selection.json");
        let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
        if self.selection_modified == Some(modified) {
            return None;
        }
        let selection = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        self.selection_modified = Some(modified);
        Some(selection)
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
        if std::fs::write(&pending, data).is_ok()
            && std::fs::rename(&pending, self.dir.join("status.json")).is_ok()
        {
            self.last_status = Some(status);
        }
    }
}
