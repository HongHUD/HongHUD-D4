//! JSON contract between the desktop and the overlay. The sender can borrow a
//! parsed build or static labels. The reader owns its data and validates it
//! before applying anything to a running session.
use serde::{Deserialize, Serialize};

pub const SELECTION_FILE: &str = "selection.json";
pub const STATUS_FILE: &str = "status.json";
pub const STOP_FILE: &str = "stop";
pub const INSTANCE_ARG: &str = "--desktop-session";

/// A desktop owns the directory before touching old status and card files.
/// Standalone replay may own another directory containing the very same JSON.
/// The kernel releases this non-inheritable lock even after a process crash.
pub fn lock_directory(dir: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;

    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(dir.join("session.lock"))
}

/// A launch, independent of guide revisions and the Windows process ID.
/// On the wire use a string so no JSON consumer rounds the 128-bit value.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(try_from = "String", into = "String")]
pub struct InstanceId(pub u128);

impl InstanceId {
    pub fn job_name(self) -> String {
        format!(r"Local\HongHUD-Overlay-{:032x}", self.0)
    }
}

impl From<InstanceId> for String {
    fn from(id: InstanceId) -> Self {
        format!("{:032x}", id.0)
    }
}

impl TryFrom<String> for InstanceId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let value = u128::from_str_radix(&text, 16).map_err(|_| "无效的会话编号")?;
        let id = Self(value);
        if value == 0 || text != String::from(id) {
            return Err("无效的会话编号");
        }
        Ok(id)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AffixStyle {
    Edge,
    #[default]
    Wash,
}

#[derive(Deserialize, Serialize)]
pub struct Selection<Build> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<InstanceId>,
    pub revision: u64,
    /// Revision of the last explicit guide or variant selection. Edits keep
    /// this watermark so an overlay can skip intermediate snapshots safely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_revision: Option<u64>,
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
pub struct Status<State, Text> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<InstanceId>,
    pub revision: u64,
    pub bd: String,
    pub variant: usize,
    pub visible: bool,
    pub visibility_requested: bool,
    pub state: State,
    /// Clear the previous match on a session exit, including idle-to-idle transitions.
    #[serde(skip)]
    pub clear_history: bool,
    pub error: Option<String>,
    pub affix_issue: Option<Text>,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot<State, Text> {
    #[serde(flatten)]
    pub current: Status<State, Text>,
    pub last_match: Option<State>,
    pub last_problem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<Quality>,
}

/// Cumulative, process-local counters. The desktop accepts only the current
/// instance and settings epoch. The surrounding status never goes to the network.
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Quality {
    pub epoch: u64,
    pub fresh: u32,
    pub unchanged: u32,
    pub invalid: u32,
    pub capture_error: u32,
    pub grab_lt4: u32,
    pub grab_4_16: u32,
    pub grab_16_33: u32,
    pub grab_33_plus: u32,
    pub ocr_fast: u32,
    pub ocr_medium: u32,
    pub ocr_slow: u32,
    pub ocr_error: u32,
    pub height_1080: u32,
    pub height_1440: u32,
    pub height_2160: u32,
    pub aspect_wide: u32,
    pub aspect_standard: u32,
    pub aspect_other: u32,
    pub input_keyboard: u32,
    pub input_controller: u32,
    pub input_unknown: u32,
    pub input_outside: u32,
    pub foreground_seconds: u32,
    pub shown_seconds: u32,
    pub gear_hit: u32,
    pub gear_miss: u32,
    pub gear_no_target: u32,
    pub gear_unknown: u32,
    pub gear_reading: u32,
    pub show_gear: u32,
    pub show_skills: u32,
    pub show_paragon: u32,
    pub show_warplan: u32,
    pub show_mercenary: u32,
    pub show_temper: u32,
    pub show_mechanic: u32,
    pub show_talisman: u32,
    pub show_hellwyrm: u32,
    pub render_failed: u32,
    pub cpu_lt5: u32,
    pub cpu_5_20: u32,
    pub cpu_20_50: u32,
    pub cpu_50_plus: u32,
    pub mem_lt128: u32,
    pub mem_128_256: u32,
    pub mem_256_512: u32,
    pub mem_512_plus: u32,
    pub gpu_lt128: u32,
    pub gpu_128_256: u32,
    pub gpu_256_512: u32,
    pub gpu_512_plus: u32,
}
