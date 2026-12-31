//! GPU probes for character selection, disconnect and the gameplay HUD.
//! A dispatch sequence writes one compact result for this exact WGC frame.
use super::wgc::ClientView;
use crate::character_class::ClassFrame;
use windows::core::Result;
use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM};

/// A frame-local action bar origin in client pixels. The vertical coordinate
/// is the measured bottom anchor, not the icon center or a desktop position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct BarPose {
    pub x: i32,
    pub y: i32,
    pub rails: [u8; 6],
    pub dividers: u8,
    pub slot_bounds: [Option<[i32; 4]>; 6],
    pub client: [usize; 2],
}

impl BarPose {
    // Slot bounds and the number of supporting dividers are diagnostics.
    // Only the sampling origin and rail tiers affect subsequent readouts.
    pub(crate) fn sampling_key(self) -> ([usize; 2], i32, i32, [u8; 6]) {
        (self.client, self.x, self.y, self.rails)
    }
    pub(super) fn frame_rect(self, i: usize, variant: usize, dx: i32, dy: i32) -> [i32; 4] {
        let h = self.client[1] as i32;
        let width = super::hud::extents(65, h)[variant & 1];
        let height = super::hud::extents(87, h)[variant >> 1];
        let x = self.slot(i).0.round() as i32 + dx - width / 2;
        let y = self.y - (131. * h as f32 / 1200.).round() as i32 + dy;
        [x, y, width, height]
    }
    pub(crate) fn slot(self, i: usize) -> (f32, f32) {
        let height = self.client[1];
        let dx = (i as f32 - 2.5) * 70. * height as f32 / 1200.;
        (
            self.x as f32 + dx,
            self.y as f32 - 79.5 * (height as f32 / 1152.),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Evidence {
    // A failed main pass can still prove a session exit from the full client.
    // Its empty action bar and input fields must never grant work.
    pub exit_check_only: bool,
    pub global_card: CardEvidence,
    pub prompts: super::prompts::Prompts,
    pub bag: Option<crate::ui_layout::BagTabs>,
    pub selection: bool,
    pub disconnect: bool,
    pub hud: Option<f32>,
    pub bar_pose: Option<BarPose>,
    pub hud_scores: [f32; 4],
    pub world_map: bool,
    pub whispers: Option<super::whispers::Bounds>,
}
impl Evidence {
    pub(super) fn from_client(
        primary: Option<Self>,
        pixels: &[u8],
        size: (usize, usize),
        whispers: Option<super::whispers::Bounds>,
    ) -> Option<Self> {
        let mut evidence = match primary {
            Some(mut e) => {
                e.refine(pixels, size);
                e
            }
            None => {
                let frame = ClassFrame::new(pixels, size.0, size.1)?;
                let disconnect = frame.disconnected();
                Self {
                    exit_check_only: true,
                    disconnect,
                    selection: !disconnect && frame.character_selection(),
                    ..Self::default()
                }
            }
        };
        evidence.set_whispers(whispers);
        Some(evidence)
    }

    /// Complete the GPU candidates from the same client readback once. All
    /// panel, input and scanner consumers share this frame's tab measurement.
    pub(super) fn refine(&mut self, pixels: &[u8], size: (usize, usize)) {
        self.bag = crate::ui_layout::BagTabs::locate(&crate::paragon::Frame {
            pixels, width: size.0, height: size.1,
        });
        self.prompts.refine(pixels, size, self.bag);
    }

    pub(super) fn set_whispers(&mut self, bounds: Option<super::whispers::Bounds>) {
        self.whispers = bounds;
        self.world_map = bounds.is_some();
    }
}
impl Default for Evidence {
    fn default() -> Self {
        Self {
            exit_check_only: false,
            prompts: Default::default(),
            global_card: CardEvidence::Unavailable,
            bag: None,
            selection: false,
            disconnect: false,
            hud: None,
            bar_pose: None,
            hud_scores: [0.; 4],
            world_map: false,
            whispers: None,
        }
    }
}

// Packed result offsets in 32-bit words. The first twelve contain the
// page flags, HUD candidate and six rails. See the constants in vision.hlsl.
const SELECTION_HINTS: usize = 12;
const SELECTION_ARGS: usize = SELECTION_HINTS + 4;
const BOTTOM_SCORES: usize = SELECTION_ARGS + 3 + 2; // dispatch arguments and two HUD poses
const EDGE_SCORES: usize = BOTTOM_SCORES + 2 * 5;
const CONFIRMED_HUD: usize = EDGE_SCORES + 4;
const BAR_ORIGIN: usize = CONFIRMED_HUD + 1 + 5; // five divider scores
const DIVIDER_COUNT: usize = BAR_ORIGIN + 2;
const PROMPT_SCORES: usize = DIVIDER_COUNT + 1;
const WORDS: usize = card_probe::OFFSET + 2;
const EMPTY: [u32; WORDS] = [0; WORDS];

fn buffer(dev: &ID3D11Device, data: &[u32], bind: D3D11_BIND_FLAG) -> Result<ID3D11Buffer> {
    let mut desc = D3D11_BUFFER_DESC {
        ByteWidth: std::mem::size_of_val(data) as u32,
        BindFlags: bind.0 as _,
        ..Default::default()
    };
    if bind.0 == 0 {
        desc.Usage = D3D11_USAGE_STAGING;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as _;
    } else if bind != D3D11_BIND_CONSTANT_BUFFER {
        desc.MiscFlags = D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as _;
        desc.StructureByteStride = 4;
    }
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: data.as_ptr().cast(),
        ..Default::default()
    };
    let mut out = None;
    unsafe {
        dev.CreateBuffer(&desc, Some(&init), Some(&mut out))?;
    }
    Ok(out.unwrap())
}

fn table(dev: &ID3D11Device, data: &[u32]) -> Result<ID3D11ShaderResourceView> {
    let b = buffer(dev, data, D3D11_BIND_SHADER_RESOURCE)?;
    let mut view = None;
    unsafe {
        dev.CreateShaderResourceView(&b, None, Some(&mut view))?;
    }
    Ok(view.unwrap())
}

struct Layout {
    prompt_offset: u32,
    size: (usize, usize),
    hints: [u32; 4],
    art: ID3D11ShaderResourceView,
    copy: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
}
pub(super) struct Detector {
    pub(crate) panels: panels::Probes,
    card_probe: Option<card_probe::Probe>,
    card_probe_failed: bool,
    pub(super) request_cards: bool,
    slot_probe: Option<slot::Probe>,
    pub(super) request_slot: bool,
    pub(super) slot: SlotObservation,
    shaders: Vec<ID3D11ComputeShader>,
    layout: Option<Layout>,
    constants: ID3D11Buffer,
    indirect: ID3D11Buffer,
    output: ID3D11Buffer,
    view: ID3D11UnorderedAccessView,
    staging: ID3D11Buffer,
}

macro_rules! shader {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso")).as_slice()
    };
}
pub(crate) mod panels;
impl Detector {
    pub(super) fn new(dev: &ID3D11Device) -> Result<Self> {
        let mut shaders = Vec::new();
        for code in [
            shader!("redAreas"),
            shader!("recheck"),
            shader!("selection"),
            shader!("crest"),
            shader!("refine"),
            shader!("modal"),
            shader!("locateBar"),
            shader!("hudBottom"),
            shader!("hudMap"),
            shader!("hud"),
            shader!("dividers"),
            shader!("alignBar"),
            shader!("rails"),
            shader!("xboxPrompts"),
        ] {
            let mut cs = None;
            unsafe {
                dev.CreateComputeShader(code, None, Some(&mut cs))?;
            }
            shaders.push(cs.unwrap());
        }
        let output = buffer(dev, &EMPTY, D3D11_BIND_UNORDERED_ACCESS)?;
        let mut view = None;
        unsafe {
            dev.CreateUnorderedAccessView(&output, None, Some(&mut view))?;
        }
        let mut indirect = None;
        unsafe {
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: 12,
                    MiscFlags: D3D11_RESOURCE_MISC_DRAWINDIRECT_ARGS.0 as _,
                    ..Default::default()
                },
                None,
                Some(&mut indirect),
            )?;
        }
        Ok(Self {
            panels: panels::Probes::default(),
            card_probe: None,
            card_probe_failed: false,
            request_cards: false,
            slot_probe: None,
            request_slot: false,
            slot: SlotObservation::Uncertain,
            indirect: indirect.unwrap(),
            shaders,
            layout: None,
            constants: buffer(dev, &[0; 12], D3D11_BIND_CONSTANT_BUFFER)?,
            output,
            view: view.unwrap(),
            staging: buffer(dev, &EMPTY, D3D11_BIND_FLAG(0))?,
        })
    }

    #[cfg(test)]
    pub(super) fn dispatch(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        src: &ID3D11Texture2D,
        origin: (usize, usize),
        size: (usize, usize),
    ) -> Result<bool> {
        Ok(self.dispatch_client(dev, ctx, src, origin, size)?.is_some())
    }

    pub(super) fn dispatch_client(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        src: &ID3D11Texture2D,
        (x, y): (usize, usize),
        size: (usize, usize),
    ) -> Result<Option<ClientView>> {
        let (w, h) = size;
        if w < 320 || h < 240 || w < h * 2 / 3 {
            return Ok(None);
        }
        if self.layout.as_ref().map(|l| l.size.1) != Some(h) {
            let mut data = ClassFrame::gpu_templates(w, h);
            super::hud::append(h, &mut data);
            let prompt_offset = data.len() as u32;
            super::prompts::append(h, &mut data);
            self.layout = Some(Layout {
                size,
                hints: [0; 4],
                prompt_offset,
                art: table(dev, &data)?,
                copy: None,
            });
        }
        let layout = self.layout.as_mut().unwrap();
        if layout.size != size {
            // Same template scale, different client origin / copy surface.
            layout.size = size;
            layout.hints = [0; 4];
            layout.copy = None;
        }
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            src.GetDesc(&mut desc);
            // WGC surfaces with SRV binding can be consumed directly. Otherwise
            // copy the client rectangle on the device, never via host memory.
            let (input, left, top) = if desc.BindFlags & D3D11_BIND_SHADER_RESOURCE.0 as u32 != 0 {
                (super::whispers::srv(dev, src)?, x, y)
            } else {
                if layout.copy.is_none() {
                    let tex = super::whispers::texture(
                        dev,
                        w as u32,
                        h as u32,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        D3D11_BIND_SHADER_RESOURCE,
                        None,
                    )?;
                    let srv = super::whispers::srv(dev, &tex)?;
                    layout.copy = Some((tex, srv));
                }
                let (tex, srv) = layout.copy.as_ref().unwrap();
                let region = D3D11_BOX {
                    left: x as _,
                    top: y as _,
                    right: (x + w) as _,
                    bottom: (y + h) as _,
                    front: 0,
                    back: 1,
                };
                ctx.CopySubresourceRegion(tex, 0, 0, 0, 0, src, 0, Some(&region));
                crate::telemetry::bytes("capture_vision_gpu_copy", w * h * 4);
                (srv.clone(), 0, 0)
            };
            let mut constants = [
                w as u32,
                h as u32,
                left as u32,
                top as u32,
                layout.prompt_offset,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ];
            constants[8..].copy_from_slice(&layout.hints);
            ctx.UpdateSubresource(&self.constants, 0, None, constants.as_ptr().cast(), 0, 0);
            ctx.CSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            let resources = [Some(input), Some(layout.art.clone())];
            ctx.CSSetShaderResources(0, Some(&resources));
            ctx.ClearUnorderedAccessViewUint(&self.view, &[0; 4]);
            let views = [Some(self.view.clone())];
            ctx.CSSetUnorderedAccessViews(0, 1, Some(views.as_ptr()), None);
            let px = |n: u32| (n * h as u32 + 720) / 1440;
            let dims = [
                (2, 1, 1),
                (2 * px(8) + 1, 3, 4),
                (0, 0, 0),
                (25, 25, 1),
                (7, 7, 5),
                (7, 7, 45),
                (
                    (2 * px(10).clamp(6, 24) + 1).div_ceil(32),
                    (2 * px(6).clamp(4, 15) + 1).div_ceil(4),
                    2,
                ),
                (25, 5, 8),
                (7, 7, 4),
                (1, 1, 1),
                (63, 5, 4),
                (1, 1, 1),
                (25, 6, 4),
                super::prompts::groups(h),
            ];
            for (cs, (a, b, c)) in self.shaders.iter().zip(dims) {
                ctx.CSSetShader(cs, None);
                if a == 0 {
                    let args = D3D11_BOX {
                        left: SELECTION_ARGS as u32 * 4,
                        right: (SELECTION_ARGS + 3) as u32 * 4,
                        top: 0,
                        bottom: 1,
                        front: 0,
                        back: 1,
                    };
                    ctx.CSSetUnorderedAccessViews(0, 1, Some([None].as_ptr()), None);
                    ctx.CopySubresourceRegion(
                        &self.indirect,
                        0,
                        0,
                        0,
                        0,
                        &self.output,
                        0,
                        Some(&args),
                    );
                    ctx.CSSetUnorderedAccessViews(0, 1, Some(views.as_ptr()), None);
                    ctx.DispatchIndirect(&self.indirect, 0);
                } else {
                    ctx.Dispatch(a, b, c);
                }
            }
            if self.request_cards && !self.card_probe_failed {
                let work = (|| -> Result<()> {
                    if self.card_probe.is_none() {
                        self.card_probe = Some(card_probe::Probe::new(dev)?);
                    }
                    self.card_probe.as_mut().unwrap().dispatch(dev, ctx, size)
                })();
                if let Err(error) = work {
                    // Keep the scalar path until capture recreates this device.
                    self.card_probe = None;
                    self.card_probe_failed = true;
                    crate::telemetry::event(crate::telemetry::Level::Warn, "gpu_card_probe_failed", error);
                }
            }
            self.slot = SlotObservation::Uncertain;
            if self.request_slot {
                if self.slot_probe.is_none() {
                    self.slot_probe = slot::Probe::new(dev).ok();
                }
                if let Some(probe) = &self.slot_probe {
                    probe.dispatch(ctx, size);
                }
            }
            self.panels.dispatch(dev, ctx, size);
            ctx.CSSetShaderResources(0, Some(&[None, None]));
            ctx.CSSetUnorderedAccessViews(0, 1, Some([None].as_ptr()), None);
            ctx.CopyResource(&self.staging, &self.output);
            let [input, _] = resources;
            Ok(Some(ClientView { input: input.unwrap(), origin: (left, top), size }))
        }
    }

    pub(super) fn read(&mut self, ctx: &ID3D11DeviceContext) -> Result<Evidence> {
        let mut data = D3D11_MAPPED_SUBRESOURCE::default();
        let words = unsafe {
            ctx.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut data))?;
            let words = data.pData.cast::<[u32; WORDS]>().read();
            ctx.Unmap(&self.staging, 0);
            words
        };
        crate::telemetry::bytes("capture_vision_result", std::mem::size_of_val(&words));
        self.panels.read(ctx);
        if self.request_slot {
            if let Some(probe) = &self.slot_probe {
                self.slot = probe.read(ctx).map(|words| slot::unique(&words)).unwrap_or_default();
            }
        }
        let layout = self.layout.as_mut().unwrap();
        layout.hints.copy_from_slice(&words[SELECTION_HINTS..SELECTION_ARGS]);
        let (w, h) = layout.size;
        let rank = if words[CONFIRMED_HUD] != 0 {
            words[CONFIRMED_HUD]
        } else {
            words[5]
        };
        let layout = usize::from(rank & 255 == 1);
        let rails = std::array::from_fn(|i| (words[6 + i] >> 30) as u8);
        // Decorations can be visible while every slot is occluded.
        let bar_pose = rails.iter().any(|&r| r != 0).then(|| {
            let mut pose = BarPose {
                x: words[BAR_ORIGIN] as i32,
                y: words[BAR_ORIGIN + 1] as i32,
                rails,
                slot_bounds: [None; 6],
                dividers: words[DIVIDER_COUNT] as u8,
                client: [w, h],
            };
            pose.slot_bounds = std::array::from_fn(|i| {
                let key = words[6 + i];
                if key == 0 {
                    return None;
                }
                let shift = 0xfff - (key & 0xfff);
                let variant = ((key >> 12) & 3) as usize;
                Some(pose.frame_rect(i, variant, (shift % 5) as i32 - 2, (shift / 5) as i32 - 2))
            });
            pose
        });
        let hud = (words[CONFIRMED_HUD] != 0 && (layout == 0 || words[DIVIDER_COUNT] >= 3))
            .then(|| words[BAR_ORIGIN] as f32 * 1152. / h as f32);
        let k = BOTTOM_SCORES + 5 * layout;
        let mut edges: [f32; 4] = std::array::from_fn(|i| f32::from_bits(words[EDGE_SCORES + i]));
        edges.sort_by(f32::total_cmp);
        let hud_scores = [
            f32::from_bits(words[k]).max(f32::from_bits(words[k + 4])),
            if layout == 0 {
                f32::from_bits(words[k + 2]).min(f32::from_bits(words[k + 3]))
            } else {
                f32::from_bits(words[k + 2])
            },
            f32::from_bits(words[k + 1]),
            (edges[1] + edges[2]) * 0.5,
        ];
        Ok(Evidence {
            exit_check_only: false,
            global_card: CardEvidence::decode(&words[card_probe::OFFSET..], self.request_cards),
            prompts: super::prompts::decode(&words[PROMPT_SCORES..card_probe::OFFSET], (w, h)),
            bag: None,
            selection: words[1] & 3 == 3 && words[1] & 12 != 0,
            disconnect: words[4] == 1022,
            hud,
            bar_pose,
            hud_scores,
            world_map: false,
            whispers: None,
        })
    }
}

mod card_probe;
pub(crate) use card_probe::CardEvidence;
mod slot;
pub(crate) use slot::SlotObservation;
#[cfg(test)]
pub(crate) mod tests;
