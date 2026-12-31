//! Requests are forecasts, never authority to publish. End-of-session pages
//! have highest priority and can be resolved from the current GPU result.
use super::{CardEvidence, Evidence};
use crate::scene::{PanelInput, Scene};

#[derive(Clone, Copy, Default)]
pub(crate) struct Request {
    pub snapshot: bool,
    pub slot: bool,
    pub cards: bool,
    pub previous: Scene,
    pub panel: Scene,
    pub revision: u64,
    pub epoch: u64,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Pixels {
    #[default]
    Client,
    Selection,
    EvidenceOnly,
}

impl Pixels {
    pub(crate) fn reduced_scene(self) -> Option<Scene> {
        match self {
            Self::Client => None,
            Self::Selection => Some(Scene::CharacterSelection),
            Self::EvidenceOnly => Some(Scene::Disconnected),
        }
    }

    /// Only expose the pixels this request actually read. A replay can have
    /// a full client for comparison, but a reduced consumer must not see it.
    pub(crate) fn input<'a>(
        self,
        client: &'a super::ClientBuffer,
        (width, height): (usize, usize),
    ) -> Option<FrameInput<'a>> {
        match self {
            Self::Client => {
                let len = width.checked_mul(height)?.checked_mul(4)?;
                (len != 0 && client.len() == len)
                    .then(|| FrameInput::Client(client.view(width, height)))
            }
            Self::Selection => Some(FrameInput::Selection),
            Self::EvidenceOnly => Some(FrameInput::Disconnected),
        }
    }
}

pub(crate) enum FrameInput<'a> {
    Client(super::client_buffer::ClientFrame<'a>),
    Selection,
    Disconnected,
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct Receipt {
    pub epoch: u64,
    pub sequence: u64,
    pub revision: u64,
    pub size: [usize; 2],
    pub selection_input: PanelInput,
    pub pixels: Pixels,
    pub source: &'static str,
    pub panel: Option<&'static str>,
    pub panel_result: bool,
    pub requested_slot: bool,
    pub requested_cards: bool,
    pub exit_check_only: bool,
    pub global_card: CardEvidence,
    pub payload: usize,
}

impl Request {
    pub(super) fn can_reduce(self) -> bool {
        !self.snapshot && !self.slot && self.previous.ends_character()
    }

    pub(crate) fn pixels(self, gpu: Option<Evidence>) -> Pixels {
        if !self.can_reduce() {
            return Pixels::Client;
        }
        match gpu {
            Some(e) if e.disconnect => Pixels::EvidenceOnly,
            Some(e) if e.selection => Pixels::Selection,
            _ => Pixels::Client,
        }
    }

    pub(crate) fn receipt(
        self,
        sequence: u64,
        size: (usize, usize),
        pixels: Pixels,
        input: PanelInput,
        scene: Scene,
        panel_result: bool,
        evidence: Evidence,
        payload: usize,
    ) -> Receipt {
        let source = match (pixels, scene) {
            (Pixels::EvidenceOnly, _) => "disconnect",
            (Pixels::Selection, _) => "selection",
            _ if self.snapshot => "snapshot",
            _ if self.slot => "slot_confirmation",
            (_, Scene::CharacterSelection | Scene::Disconnected) => "transition_or_fallback",
            (_, Scene::Equipment | Scene::Talisman) => "equipment",
            (_, Scene::SkillTree(_) | Scene::Paragon(_) | Scene::Warplan) => "panel",
            (_, Scene::WorldMap | Scene::GameplayHud) => "hud_map",
            _ => "scene_validation",
        };
        Receipt {
            epoch: self.epoch,
            sequence,
            revision: self.revision,
            size: [size.0, size.1],
            selection_input: input,
            pixels,
            source,
            panel: match self.panel {
                Scene::SkillTree(_) => Some("skill_tree"),
                Scene::Paragon(_) => Some("paragon"),
                Scene::Warplan => Some("warplan"),
                _ => None,
            },
            panel_result,
            requested_slot: self.slot,
            requested_cards: self.cards,
            exit_check_only: evidence.exit_check_only,
            global_card: evidence.global_card,
            payload,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_exits_need_no_pixels_and_never_expose_a_client() {
        let empty = crate::capture::ClientBuffer::default();
        assert!(Pixels::Client.input(&empty, (1920, 1080)).is_none());
        assert!(Pixels::Client.input(&empty, (usize::MAX, 1080)).is_none());
        assert!(matches!(Pixels::Selection.input(&empty, (1920, 1080)), Some(FrameInput::Selection)));
        assert!(matches!(Pixels::EvidenceOnly.input(&empty, (1920, 1080)),
            Some(FrameInput::Disconnected)));
    }

    #[test]
    fn exit_requires_current_evidence_and_yields_to_pixel_consumers() {
        let selection = Some(Evidence {
            selection: true,
            ..Default::default()
        });
        let disconnected = Some(Evidence {
            disconnect: true,
            selection: true,
            ..Default::default()
        });
        for previous in [Scene::CharacterSelection, Scene::Disconnected, Scene::Unknown, Scene::Equipment] {
            let request = Request { previous, ..Default::default() };
            assert_eq!(request.pixels(None), Pixels::Client);
            assert_eq!(request.pixels(Some(Evidence::default())), Pixels::Client);
            for (evidence, reduced) in [(selection, Pixels::Selection), (disconnected, Pixels::EvidenceOnly)] {
                let expected = match previous {
                    Scene::CharacterSelection | Scene::Disconnected => reduced,
                    _ => Pixels::Client,
                };
                assert_eq!(request.pixels(evidence), expected);
                assert_eq!(Request { slot: true, ..request }.pixels(evidence), Pixels::Client);
                assert_eq!(Request { snapshot: true, ..request }.pixels(evidence), Pixels::Client);
            }
        }
    }
}
