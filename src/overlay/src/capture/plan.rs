//! Requests are forecasts, never authority to publish. End-of-session pages
//! have highest priority and can be resolved from the current GPU result.
use super::{CardEvidence, Evidence};
use crate::scene::{PanelInput, Scene};
use windows::Win32::Graphics::{
    Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BIND_FLAG},
    Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
};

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
    Details,
    EvidenceOnly,
}

impl Pixels {
    pub(crate) fn reduced_scene(self) -> Option<Scene> {
        match self {
            Self::Client => None,
            Self::Details => Some(Scene::CharacterSelection),
            Self::EvidenceOnly => Some(Scene::Disconnected),
        }
    }

    /// Only expose the pixels this request actually read. A replay can have
    /// a full client for comparison, but a reduced consumer must not see it.
    pub(crate) fn input<'a>(
        self,
        client: &'a super::ClientBuffer,
        (width, height): (usize, usize),
        details: &'a [u8],
    ) -> Option<FrameInput<'a>> {
        match self {
            Self::Client => {
                let len = width.checked_mul(height)?.checked_mul(4)?;
                (len != 0 && client.len() == len)
                    .then(|| FrameInput::Client(client.view(width, height)))
            }
            Self::Details => {
                let rect = crate::hero_select::client_region((width, height))?;
                (details.len() == rect.w as usize * rect.h as usize * 4)
                    .then_some(FrameInput::Details { height, rect, pixels: details })
            }
            Self::EvidenceOnly => Some(FrameInput::Disconnected),
        }
    }
}

pub(crate) enum FrameInput<'a> {
    Client(super::client_buffer::ClientFrame<'a>),
    Details { height: usize, rect: crate::matcher::RectI, pixels: &'a [u8] },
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
            Some(e) if e.selection => Pixels::Details,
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
            (Pixels::Details, _) => "hero_details",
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

// Kept with the capture device. Neither the allocation nor the pixels are
// shared with the full-client buffer used for worker snapshots.
#[derive(Default)]
pub(super) struct Details {
    staging: Option<((usize, usize), ID3D11Texture2D)>,
    pub(super) bytes: Vec<u8>,
}

impl Details {
    pub(super) fn read(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        source: &ID3D11Texture2D,
        origin: (usize, usize),
        client: (usize, usize),
    ) -> bool {
        let Some(r) = crate::hero_select::client_region(client) else {
            return false;
        };
        let size = (r.w as usize, r.h as usize);
        let offset = (origin.0 + r.x as usize, origin.1 + r.y as usize);
        if self.staging.as_ref().is_none_or(|s| s.0 != size) {
            let Ok(staging) = super::whispers::texture(
                dev,
                size.0 as _,
                size.1 as _,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D3D11_BIND_FLAG(0),
                None,
            ) else {
                return false;
            };
            self.staging = Some((size, staging));
        }
        let staging = &self.staging.as_ref().unwrap().1;
        crate::telemetry::bytes("capture_wgc_requested", size.0 * size.1 * 4);
        let _read = crate::telemetry::span("capture_details_readback");
        // The caller validated the client on this source texture. The region
        // lies wholly inside it. Include WGC decoration offsets exactly once.
        let result = unsafe {
            let mut desc = Default::default();
            source.GetDesc(&mut desc);
            let extent = (desc.Width as usize, desc.Height as usize);
            super::readback::copy_client(ctx, source, staging, extent, offset, size);
            super::readback::receive_timed(ctx, staging, size, &mut self.bytes, None, None)
        };
        result == super::CaptureStatus::NewFrame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_inputs_do_not_expose_a_client_or_detail_view() {
        let empty = crate::capture::ClientBuffer::default();
        assert!(Pixels::Client.input(&empty, (1920, 1080), &[]).is_none());
        assert!(Pixels::Client.input(&empty, (usize::MAX, 1080), &[]).is_none());
        assert!(Pixels::Details.input(&empty, (1920, 1080), &[]).is_none());
        assert!(matches!(Pixels::EvidenceOnly.input(&empty, (1920, 1080), &[]),
            Some(FrameInput::Disconnected)));
    }

    #[test]
    fn exit_requires_current_evidence_and_yields_to_pixel_consumers() {
        let request = Request {
            previous: Scene::CharacterSelection,
            ..Default::default()
        };
        let selection = Some(Evidence {
            selection: true,
            ..Default::default()
        });
        let disconnected = Some(Evidence {
            disconnect: true,
            selection: true,
            ..Default::default()
        });
        assert_eq!(request.pixels(None), Pixels::Client);
        assert_eq!(request.pixels(Some(Evidence::default())), Pixels::Client);
        assert_eq!(request.pixels(selection), Pixels::Details);
        assert_eq!(request.pixels(disconnected), Pixels::EvidenceOnly);
        for forced in [
            Request {
                slot: true,
                ..request
            },
            Request {
                snapshot: true,
                ..request
            },
            Request {
                previous: Scene::Equipment,
                ..request
            },
        ] {
            assert_eq!(forced.pixels(disconnected), Pixels::Client);
            assert_eq!(forced.pixels(selection), Pixels::Client);
        }
    }
}
