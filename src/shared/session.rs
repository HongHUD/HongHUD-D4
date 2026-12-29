//! JSON contract between the desktop and the overlay. The sender can borrow a
//! parsed build or static labels. The reader owns its data and validates it
//! before applying anything to a running session.
use serde::{Deserialize, Serialize};

pub const SELECTION_FILE: &str = "selection.json";
pub const STATUS_FILE: &str = "status.json";
pub const STOP_FILE: &str = "stop";

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AffixStyle {
    Edge,
    #[default]
    Wash,
}

#[derive(Deserialize, Serialize)]
pub struct Selection<Build> {
    pub revision: u64,
    pub build_key: String,
    pub build: Build,
    pub variant: usize,
    /// Missing means retain the latest F9/tray choice. Explicit false is a command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    #[serde(default)]
    pub affix_style: AffixStyle,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
pub struct Status<State, Hero, Text> {
    pub revision: u64,
    pub bd: String,
    pub variant: usize,
    pub visible: bool,
    pub visibility_requested: bool,
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hero: Option<Hero>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_hero: Option<Hero>,
    pub game_class: Option<Text>,
    /// Internal change detection even when both the class and page are unknown.
    #[serde(skip)]
    pub reset_character: bool,
    pub error: Option<String>,
    pub affix_issue: Option<Text>,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot<State, Hero, Text> {
    #[serde(flatten)]
    pub current: Status<State, Hero, Text>,
    pub last_match: Option<State>,
    pub last_problem: Option<String>,
}
