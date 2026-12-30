//! Compute on the WGC device before the shared BGRA readback.
use windows::core::Result;
use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::*};

/// Verified rectangles in the current game client, in half-open pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Bounds {
    pub progress: [i32; 4],
    pub tree: [i32; 4],
}
impl Bounds {
    fn unpack(key: u32, (w, h): (usize, usize)) -> Option<Self> {
        if key == 0 {
            return None;
        }
        // Mirror the shader's round-to-nearest-even after the same float
        // conversion, including for odd-width or odd-height clients.
        let scale = h as f32 / 1200.;
        let px = |n: f32| (n * scale).round_ties_even() as i32;
        let variant = (key >> 11 & 7) as i32;
        let shift = (key >> 14 & 15) as i32;
        let x = (w / 2) as i32 + (key & 63) as i32 - 24 + px(-31.);
        let y = h as i32 + ((key >> 6) & 31) as i32 - 12 + px(-108.5);
        let width = h as i32 / 4 + variant / 2;
        let height = h as i32 * 29 / 1200 + variant % 2;
        let side = px(50.);
        let left = x + width + px(15.) + shift % 3 - 1;
        let top = y + ((height - side) as f32 * 0.5).round_ties_even() as i32 + shift / 3 - 1;
        Some(Self {
            progress: [x, y, width, height],
            tree: [left, top, side, side],
        })
    }
}

pub(super) struct Detector {
    shader: ID3D11ComputeShader,
    sampler: ID3D11SamplerState,
    border: ID3D11ShaderResourceView,
    skull: ID3D11ShaderResourceView,
    strip: Option<(usize, ID3D11Texture2D, ID3D11ShaderResourceView)>,
    layout: ID3D11Buffer,
    extent: Option<[u32; 4]>,
    output: ID3D11Texture2D,
    view: ID3D11UnorderedAccessView,
    staging: ID3D11Texture2D,
}

pub(super) fn texture(
    dev: &ID3D11Device,
    w: u32,
    h: u32,
    format: DXGI_FORMAT,
    bind: D3D11_BIND_FLAG,
    pixels: Option<&[u8]>,
) -> Result<ID3D11Texture2D> {
    let mut desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BindFlags: bind.0 as u32,
        ..Default::default()
    };
    if bind.0 == 0 {
        desc.Usage = D3D11_USAGE_STAGING;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    }
    let init = pixels.map(|p| {
        assert_eq!(p.len(), w as usize * h as usize * 4);
        D3D11_SUBRESOURCE_DATA {
            pSysMem: p.as_ptr().cast(),
            SysMemPitch: w * 4,
            ..Default::default()
        }
    });
    let mut tex = None;
    unsafe {
        dev.CreateTexture2D(&desc, init.as_ref().map(std::ptr::from_ref), Some(&mut tex))?;
    }
    Ok(tex.unwrap())
}

pub(super) fn srv(dev: &ID3D11Device, tex: &ID3D11Texture2D) -> Result<ID3D11ShaderResourceView> {
    let mut view = None;
    unsafe {
        dev.CreateShaderResourceView(tex, None, Some(&mut view))?;
    }
    Ok(view.unwrap())
}

impl Detector {
    pub(super) fn new(dev: &ID3D11Device) -> Result<Self> {
        let (mut shader, mut sampler, mut view) = (None, None, None);
        let mut layout = None;
        unsafe {
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: 16,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut layout),
            )?;
        }
        let output = texture(
            dev,
            1,
            1,
            DXGI_FORMAT_R32_UINT,
            D3D11_BIND_UNORDERED_ACCESS,
            None,
        )?;
        let staging = texture(dev, 1, 1, DXGI_FORMAT_R32_UINT, D3D11_BIND_FLAG(0), None)?;
        unsafe {
            dev.CreateComputeShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/whispers.cso")),
                None,
                Some(&mut shader),
            )?;
            dev.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxAnisotropy: 1,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            dev.CreateUnorderedAccessView(&output, None, Some(&mut view))?;
        }
        let art: &[u8; 184000] = include_bytes!("../../../../data/scene-whispers.bin");
        let (frame, icon) = art.split_at(600 * 60 * 4);
        let template = |w, h, p| {
            srv(
                dev,
                &texture(
                    dev,
                    w,
                    h,
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    D3D11_BIND_SHADER_RESOURCE,
                    Some(p),
                )?,
            )
        };
        Ok(Self {
            shader: shader.unwrap(),
            sampler: sampler.unwrap(),
            border: template(600, 60, frame)?,
            skull: template(100, 100, icon)?,
            strip: None,
            layout: layout.unwrap(),
            extent: None,
            output,
            view: view.unwrap(),
            staging,
        })
    }

    // A shared main-pass view eliminates both the second SRV request and
    // (for a non-bindable WGC texture) the second device-local crop.
    pub(super) fn dispatch_shared(
        &mut self,
        ctx: &ID3D11DeviceContext,
        client: super::wgc::ClientView,
    ) -> bool {
        let (w, h) = client.size;
        if h < 1080 || w < h {
            return false;
        }
        let (x, y) = client.origin;
        self.strip = None;
        self.submit(ctx, client.input, [(x + w / 2 - h / 2) as u32, (y + h - h / 7) as u32], h);
        true
    }

    pub(super) fn dispatch(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        src: &ID3D11Texture2D,
        (x, y): (usize, usize),
        (w, h): (usize, usize),
    ) -> Result<bool> {
        if h < 360 || w < h {
            return Ok(false);
        }
        // A centered strip one client height wide preserves the UI scale on ultrawide windows.
        let rows = h / 7;
        let left = (x + w / 2 - h / 2) as u32;
        let top = (y + h - rows) as u32;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { src.GetDesc(&mut desc) };
        let direct = (desc.BindFlags & D3D11_BIND_SHADER_RESOURCE.0 as u32 != 0)
            .then(|| srv(dev, src).ok())
            .flatten();
        let (input, offset) = if let Some(input) = direct {
            self.strip = None;
            (input, [left, top])
        } else {
            if self.strip.as_ref().map(|v| v.0) != Some(h) {
                let tex = texture(
                    dev,
                    h as u32,
                    rows as u32,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    D3D11_BIND_SHADER_RESOURCE,
                    None,
                )?;
                self.strip = Some((h, tex.clone(), srv(dev, &tex)?));
            }
            let (_, tex, input) = self.strip.as_ref().unwrap();
            let region = D3D11_BOX {
                left,
                right: left + h as u32,
                top,
                bottom: top + rows as u32,
                front: 0,
                back: 1,
            };
            unsafe { ctx.CopySubresourceRegion(tex, 0, 0, 0, 0, src, 0, Some(&region)) };
            crate::telemetry::bytes("capture_whispers_gpu_copy", h * rows * 4);
            (input.clone(), [0, 0])
        };
        self.submit(ctx, input, offset, h);
        Ok(true)
    }

    fn submit(&mut self, ctx: &ID3D11DeviceContext, input: ID3D11ShaderResourceView, offset: [u32; 2], h: usize) {
        let extent = [offset[0], offset[1], h as u32, (h / 7) as u32];
        unsafe {
            if self.extent != Some(extent) {
                ctx.UpdateSubresource(&self.layout, 0, None, extent.as_ptr().cast(), 0, 0);
                self.extent = Some(extent);
            }
            ctx.CSSetConstantBuffers(1, Some(&[Some(self.layout.clone())]));
            ctx.ClearUnorderedAccessViewUint(&self.view, &[0; 4]);
            ctx.CSSetShader(&self.shader, None);
            ctx.CSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.CSSetShaderResources(
                0,
                Some(&[
                    Some(input),
                    Some(self.border.clone()),
                    Some(self.skull.clone()),
                ]),
            );
            ctx.CSSetUnorderedAccessViews(0, 1, Some([Some(self.view.clone())].as_ptr()), None);
            // Each span has at most two legal integer sizes. If 29*h/1200
            // is integral, h/4 is integral too, so there is just one pair.
            let variants = if h % 1200 == 0 {
                1
            } else if h % 4 == 0 {
                2
            } else {
                4
            };
            ctx.Dispatch(49, 25, variants);
            ctx.CSSetShaderResources(0, Some(&[None, None, None]));
            ctx.CSSetConstantBuffers(1, Some(&[None]));
            ctx.CSSetUnorderedAccessViews(0, 1, Some([None].as_ptr()), None);
            ctx.CopyResource(&self.staging, &self.output);
        }
    }

    #[cfg(test)]
    pub(super) fn read(&self, ctx: &ID3D11DeviceContext) -> Result<bool> {
        self.key(ctx).map(|k| k != 0)
    }
    pub(super) fn bounds(
        &self,
        ctx: &ID3D11DeviceContext,
        size: (usize, usize),
    ) -> Result<Option<Bounds>> {
        self.key(ctx).map(|k| Bounds::unpack(k, size))
    }
    fn key(&self, ctx: &ID3D11DeviceContext) -> Result<u32> {
        let mut data = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            ctx.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut data))?;
            let hit = data.pData.cast::<u32>().read();
            ctx.Unmap(&self.staging, 0);
            crate::telemetry::bytes("capture_whispers_result", std::mem::size_of_val(&hit));
            Ok(hit)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;

    pub(crate) fn hardware() -> impl FnMut(&image::RgbaImage) -> bool {
        let (mut dev, mut ctx) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )
            .unwrap();
        }
        let dev = dev.unwrap();
        let ctx = ctx.unwrap();
        let mut detector = Detector::new(&dev).unwrap();
        move |image| {
            let (w, h) = image.dimensions();
            let mut pixels = image.as_raw().clone();
            for p in pixels.chunks_exact_mut(4) {
                p.swap(0, 2);
            }
            let src = texture(
                &dev,
                w,
                h,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D3D11_BIND_SHADER_RESOURCE,
                Some(&pixels),
            )
            .unwrap();
            detector
                .dispatch(&dev, &ctx, &src, (0, 0), (w as usize, h as usize))
                .unwrap()
                && detector.read(&ctx).unwrap()
        }
    }

    #[test]
    fn empty_result_and_recorded_progress_bounds() {
        assert_eq!(Bounds::unpack(0, (2560, 1440)), None);
        // Geometry corresponding to measured bar / tree pairs. Only the
        // template variant and pixel offsets contribute to the decoded boxes.
        for (size, x, y, v, s, progress, tree) in [
            (
                (2560, 1351),
                24,
                12,
                3,
                4,
                [1245, 1229, 338, 33],
                [1600, 1217, 56, 56],
            ),
            (
                (2560, 1440),
                25,
                12,
                1,
                1,
                [1244, 1310, 360, 35],
                [1622, 1297, 60, 60],
            ),
        ] {
            let key = (s << 14) | (v << 11) | (y << 6) | x;
            for quality in [1, 16383] {
                assert_eq!(
                    Bounds::unpack(key | (quality << 18), size),
                    Some(Bounds { progress, tree })
                );
            }
        }
    }

    #[test]
    #[ignore = "requires a D3D11 hardware device and D4_WHISPERS_REPLAY manifest"]
    fn whispers_replay() {
        let mut detect = hardware();
        let inputs: Vec<(String, String, bool)> = serde_json::from_slice(
            &std::fs::read(std::env::var_os("D4_WHISPERS_REPLAY").unwrap()).unwrap(),
        )
        .unwrap();
        let mut missed = vec![];
        let mut hits = 0;
        for (id, path, expected) in &inputs {
            let image = image::load_from_memory(&std::fs::read(path).unwrap())
                .unwrap_or_else(|error| panic!("{id}: {error}"))
                .into_rgba8();
            let found = detect(&image);
            hits += usize::from(found);
            if found != *expected {
                missed.push(id);
            }
        }
        eprintln!("{} inputs, {hits} hits", inputs.len());
        assert!(missed.is_empty(), "{missed:?}");
    }
}
