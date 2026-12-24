//! Compute on the WGC device before the shared BGRA readback.
use windows::core::Result;
use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::*};

pub(super) struct Detector {
    shader: ID3D11ComputeShader,
    sampler: ID3D11SamplerState,
    border: ID3D11ShaderResourceView,
    skull: ID3D11ShaderResourceView,
    strip: Option<(usize, ID3D11Texture2D, ID3D11ShaderResourceView)>,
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
            output,
            view: view.unwrap(),
            staging,
        })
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
        let left = x + w / 2 - h / 2;
        let region = D3D11_BOX {
            left: left as u32,
            right: (left + h) as u32,
            top: (y + h - rows) as u32,
            bottom: (y + h) as u32,
            front: 0,
            back: 1,
        };
        unsafe {
            ctx.CopySubresourceRegion(tex, 0, 0, 0, 0, src, 0, Some(&region));
            ctx.ClearUnorderedAccessViewUint(&self.view, &[0; 4]);
            ctx.CSSetShader(&self.shader, None);
            ctx.CSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.CSSetShaderResources(
                0,
                Some(&[
                    Some(input.clone()),
                    Some(self.border.clone()),
                    Some(self.skull.clone()),
                ]),
            );
            ctx.CSSetUnorderedAccessViews(0, 1, Some([Some(self.view.clone())].as_ptr()), None);
            ctx.Dispatch(49, 25, 3);
            ctx.CSSetShaderResources(0, Some(&[None, None, None]));
            ctx.CSSetUnorderedAccessViews(0, 1, Some([None].as_ptr()), None);
            ctx.CopyResource(&self.staging, &self.output);
        }
        Ok(true)
    }

    pub(super) fn read(&self, ctx: &ID3D11DeviceContext) -> Result<bool> {
        let mut data = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            ctx.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut data))?;
            let hit = data.pData.cast::<u32>().read() != 0;
            ctx.Unmap(&self.staging, 0);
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
    #[ignore = "requires a D3D11 hardware device"]
    fn whispers_only() {
        let mut detect = hardware();
        let mut image = image::open("../../test/fixtures/realms/realm-season-map.png")
            .unwrap()
            .into_rgba8();
        for (x, y, p) in image.enumerate_pixels_mut() {
            if y < 1280 || y > 1368 || x < 1230 || x > 1690 {
                *p = image::Rgba([0; 4]);
            }
        }
        assert!(detect(&image));
        for (lo, hi, top, bottom) in [
            (1608, 1690, 1280, 1368),
            (1230, 1605, 1280, 1368),
            (1416, 1433, 1318, 1338),
        ] {
            let mut masked = image.clone();
            for x in lo..hi {
                for y in top..bottom {
                    masked.put_pixel(x, y, image::Rgba([0; 4]));
                }
            }
            assert!(!detect(&masked), "{lo}");
            assert!(detect(&image));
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
