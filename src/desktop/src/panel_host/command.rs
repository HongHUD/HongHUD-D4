//! Typed boundary for the flat WebView protocol. Each message has one owner.
use crate::{target_card, world_boss};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum Command {
    Card(target_card::Message),
    Ready {
        ready: bool,
    },
    GuideSite {
        #[serde(rename = "guideSite")]
        url: String,
    },
    Language {
        #[serde(rename = "gameLanguage")]
        locale: Locale,
    },
    Boss {
        boss: world_boss::Command,
    },
    Update(crate::update::Request),
    Library(Library),
    OpenReports {
        open_scene_reports: bool,
    },
    OpenLog {
        open_log_directory: bool,
    },
    Privacy {
        open_privacy: bool,
    },
    Tab {
        usage_tab: Tab,
        build_key: u64,
    },
    Preference(Preference),
    Restore {
        restore: bool,
        build_key: u64,
    },
    Paste {
        paste_guide: bool,
    },
    Cancel {
        cancel_import: bool,
    },
    Refresh {
        refresh: bool,
        build_key: u64,
    },
    Import {
        import: String,
        #[serde(default)]
        online: bool,
        #[serde(rename = "articleUrl")]
        article: Option<String>,
    },
    Offer(OfferChoice),
    Core {
        core_affix: String,
        checked: bool,
        bd: String,
        build_key: u64,
    },
    Variant {
        variant: usize,
        build_key: u64,
    },
}

// An explicit null must not bypass the stale-key check on shelf commands.
// Only omission represents an absent key.
fn present_number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    u64::deserialize(d).map(Some)
}

impl Command {
    pub(super) fn parse(raw: &str, key: u64) -> Option<Self> {
        // Serde can also decode tuple-like JSON arrays as structs. The panel
        // protocol is always a named object, including one-field commands.
        if !raw.trim_start().starts_with('{') {
            return None;
        }
        let command: Self = serde_json::from_str(raw).ok()?;
        let expected = match &command {
            Self::Library(library) => library.build_key,
            Self::Refresh { build_key, .. }
            | Self::Restore { build_key, .. }
            | Self::Core { build_key, .. }
            | Self::Tab { build_key, .. }
            | Self::Variant { build_key, .. } => Some(*build_key),
            // Offers carry a ticket. Target cards carry revision, variant and
            // index, which target_card checks immediately before saving.
            _ => None,
        };
        expected.is_none_or(|sent| sent == key).then_some(command)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Tab { Gear, Skills, Boards, Merc, Warplan, Compare }

impl Tab {
    pub(super) fn counter(&self) -> &'static str {
        match self {
            Self::Gear => "tab_gear", Self::Skills => "tab_skills",
            Self::Boards => "tab_boards", Self::Merc => "tab_merc",
            Self::Warplan => "tab_warplan", Self::Compare => "gear_compare",
        }
    }
}

#[derive(Deserialize)]
pub(super) enum Locale {
    #[serde(rename = "zhCN")]
    Chinese,
    #[serde(rename = "enUS")]
    English,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Preference {
    SnapshotHotkey(u64),
    BossGameplayOnly(bool),
    HellwyrmMinimap(bool),
    HellwyrmWorld(bool),
    AlwaysShowAffixDetails(bool),
    PerfTelemetry(bool),
    DiagnosticsMaxMb(u64),
    QualitySharing(bool),
}

#[derive(Deserialize)]
pub(super) struct Library {
    pub guide: String,
    #[serde(default, deserialize_with = "present_number")]
    build_key: Option<u64>,
    #[serde(flatten)]
    pub action: ShelfAction,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ShelfAction {
    History {},
    Version {
        stamp: u64,
    },
    Source {},
    Article {},
    Note {
        text: String,
    },
    Undo {},
    Open {},
    Move {
        on: bool,
        anchor: Option<String>,
        after: bool,
    },
    Star {
        on: bool,
    },
    Forget {},
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OfferChoice {
    pub offer_ticket: u64,
    pub choose_index: Option<usize>,
    #[serde(default)]
    pub save_update: bool,
    #[serde(default)]
    pub favorite_only: bool,
}
