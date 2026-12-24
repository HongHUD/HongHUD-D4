//! GPU probes for character selection, disconnect and the gameplay HUD.
//! A dispatch sequence writes one compact result for this exact WGC frame.
use crate::character_class::{CharacterClass, ClassFrame};
use crate::skill_progress::identity::{gpu_icons, Vote};
use windows::core::Result;
use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Evidence {
    pub selection: bool,
    pub disconnect: bool,
    pub hud: Option<f32>,
    pub left_bar: Option<u16>,
    pub hud_scores: [f32; 4],
    pub vote: Vote,
    pub world_map: bool,
}
impl Default for Evidence {
    fn default() -> Self {
        Self {
            selection: false,
            disconnect: false,
            hud: None,
            left_bar: None,
            hud_scores: [0.; 4],
            vote: Vote::NoIcon,
            world_map: false,
        }
    }
}

const WORDS: usize = 328;
const ICON_WORDS: usize = 258;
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
    size: (usize, usize),
    hints: [u32; 4],
    art: ID3D11ShaderResourceView,
    copy: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
}
pub(super) struct Detector {
    shaders: Vec<ID3D11ComputeShader>,
    icons: ID3D11ShaderResourceView,
    owners: Vec<(CharacterClass, u32)>,
    layout: Option<Layout>,
    constants: ID3D11Buffer,
    indirect: ID3D11Buffer,
    cache: ID3D11UnorderedAccessView,
    output: ID3D11Buffer,
    view: ID3D11UnorderedAccessView,
    staging: ID3D11Buffer,
}

macro_rules! shader {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso")).as_slice()
    };
}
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
            shader!("hudBottom"),
            shader!("hudMap"),
            shader!("hud"),
            shader!("rails"),
            shader!("skills"),
        ] {
            let mut cs = None;
            unsafe {
                dev.CreateComputeShader(code, None, Some(&mut cs))?;
            }
            shaders.push(cs.unwrap());
        }
        let data = gpu_icons();
        let owners: Vec<_> = data
            .chunks_exact(ICON_WORDS)
            .map(|v| (CharacterClass::ALL[v[0] as usize], v[1]))
            .collect();
        assert!(owners.len() <= 1024);
        let output = buffer(dev, &EMPTY, D3D11_BIND_UNORDERED_ACCESS)?;
        let mut view = None;
        unsafe {
            dev.CreateUnorderedAccessView(&output, None, Some(&mut view))?;
        }
        let history = buffer(dev, &vec![0; 6 * 10 * 264], D3D11_BIND_UNORDERED_ACCESS)?;
        let mut cache = None;
        let mut indirect = None;
        unsafe {
            dev.CreateUnorderedAccessView(&history, None, Some(&mut cache))?;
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
            indirect: indirect.unwrap(),
            cache: cache.unwrap(),
            shaders,
            owners,
            icons: table(dev, &data)?,
            layout: None,
            constants: buffer(dev, &[0; 12], D3D11_BIND_CONSTANT_BUFFER)?,
            output,
            view: view.unwrap(),
            staging: buffer(dev, &EMPTY, D3D11_BIND_FLAG(0))?,
        })
    }

    pub(super) fn dispatch(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        src: &ID3D11Texture2D,
        (x, y): (usize, usize),
        size: (usize, usize),
    ) -> Result<bool> {
        let (w, h) = size;
        if w < 320 || h < 240 || w < h * 2 / 3 {
            return Ok(false);
        }
        if self.layout.as_ref().map(|l| l.size) != Some(size) {
            self.layout = Some(Layout {
                size,
                hints: [0; 4],
                art: {
                    let mut data = ClassFrame::gpu_templates(w, h);
                    super::hud::append(h, &mut data);
                    table(dev, &data)?
                },
                copy: None,
            });
        }
        let layout = self.layout.as_mut().unwrap();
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
                (srv.clone(), 0, 0)
            };
            let mut constants = [
                w as u32,
                h as u32,
                left as u32,
                top as u32,
                self.owners.len() as u32,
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
            ctx.CSSetShaderResources(
                0,
                Some(&[
                    Some(input),
                    Some(layout.art.clone()),
                    Some(self.icons.clone()),
                ]),
            );
            ctx.ClearUnorderedAccessViewUint(&self.view, &[0; 4]);
            let views = [Some(self.view.clone()), Some(self.cache.clone())];
            ctx.CSSetUnorderedAccessViews(0, 2, Some(views.as_ptr()), None);
            let px = |n: u32| (n * h as u32 + 720) / 1440;
            let dims = [
                (2, 1, 1),
                (2 * px(8) + 1, 3, 4),
                (0, 0, 0),
                (25, 25, 1),
                (7, 7, 8),
                (7, 7, 72),
                (25, 4, 52),
                (7, 7, 4),
                (1, 1, 1),
                (1, 1, 1),
                (6, 10, 1),
            ];
            for (cs, (a, b, c)) in self.shaders.iter().zip(dims) {
                ctx.CSSetShader(cs, None);
                if a == 0 {
                    let args = D3D11_BOX {
                        left: 112 * 4,
                        right: 115 * 4,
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
            ctx.CSSetShaderResources(0, Some(&[None, None, None]));
            ctx.CSSetUnorderedAccessViews(0, 2, Some([None, None].as_ptr()), None);
            ctx.CopyResource(&self.staging, &self.output);
        }
        Ok(true)
    }

    // Class aggregation is shared across the six slots. Different art for a
    // single Power cannot supply the second vote on a softened bar.
    fn vote(&self, words: &[u32; WORDS]) -> Vote {
        let mut first = None;
        let mut sufficient = false;
        for (i, slot) in words[12..108].chunks_exact(16).enumerate() {
            let score = |v: u32| (v >> 10) as f32 / 4194303.;
            let mut best = 0;
            let mut other = 0;
            for hero in 0..8 {
                let word = slot[hero];
                if word > best {
                    other = best;
                    best = word;
                } else {
                    other = other.max(word);
                }
            }
            if score(best) < 0.85 || score(best) - score(other) < 0.16 {
                best = 0;
                other = 0;
                for hero in 0..8 {
                    let word = slot[hero].max(slot[8 + hero]);
                    if word > best {
                        other = best;
                        best = word;
                    } else {
                        other = other.max(word);
                    }
                }
            }
            if score(best) < 0.72 || score(best) - score(other) < 0.10 {
                continue;
            }
            let Some(&(class, power)) = self.owners.get(1023 - (best & 1023) as usize) else {
                return Vote::NoIcon;
            };
            let (previous, id) = *first.get_or_insert((class, power));
            if previous != class {
                return Vote::Conflict;
            }
            sufficient |= words[6 + i] == 2 || power != id;
        }
        match first {
            Some((hero, _)) if sufficient => Vote::Skill(hero),
            _ => Vote::NoIcon,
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
        let layout = self.layout.as_mut().unwrap();
        layout.hints.copy_from_slice(&words[108..112]);
        let (w, h) = layout.size;
        let hud = match words[327] & 255 {
            0 => None,
            52 => Some(w as f32 / (h as f32 / 1152.) / 2.),
            n @ 1..=51 => Some((458 + 2 * (52 - n)) as f32),
            _ => None,
        };
        // Diagnostics use the confirmed layout, or the strongest decoration
        // pair when the HUD is incomplete. Scores never supply an alternate verdict.
        let rank = if hud.is_some() { words[327] } else { words[5] };
        let layout = match rank & 255 {
            1..=52 => 52 - (rank & 255) as usize,
            _ => 0,
        };
        let k = 115 + 4 * layout;
        let mut edges: [f32; 4] = std::array::from_fn(|i| f32::from_bits(words[323 + i]));
        edges.sort_by(f32::total_cmp);
        let hud_scores = [
            f32::from_bits(words[k]),
            f32::from_bits(words[k + 2]).min(f32::from_bits(words[k + 3])),
            f32::from_bits(words[k + 1]),
            (edges[1] + edges[2]) * 0.5,
        ];
        Ok(Evidence {
            selection: words[1] & 3 == 3 && words[1] & 12 != 0,
            disconnect: words[4] == 1022,
            hud,
            left_bar: match words[5] & 255 {
                n @ 1..=51 => Some((458 + 2 * (52 - n)) as u16),
                _ => None,
            },
            hud_scores,
            vote: self.vote(&words),
            world_map: false,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
