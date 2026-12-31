//! D3D11 resources owned by the single serial OCR worker. The queue and the
//! scratch allocation are shared by the detector and the recognition network.
use windows::Win32::Graphics::{Direct3D::*, Direct3D11::*, Dxgi::*};

use super::super::{DETECTOR_NORMALIZATION, RECOGNIZER_NORMALIZATION};
pub(super) use super::Result;
use super::{
    detector,
    parameters::{Samples, MAX_AXES, MAX_PIXELS},
    recognizer,
};
use crate::telemetry;

mod workspace;
use workspace::Workspace;

const TABLE: [[f32; 4]; 256] = {
    let mut table = [[0.; 4]; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = [
            DETECTOR_NORMALIZATION[0][i],
            DETECTOR_NORMALIZATION[1][i],
            DETECTOR_NORMALIZATION[2][i],
            RECOGNIZER_NORMALIZATION[0][i],
        ];
        i += 1;
    }
    table
};
const SCRATCH: usize = if detector::SCRATCH > recognizer::SCRATCH {
    detector::SCRATCH
} else {
    recognizer::SCRATCH
};

pub struct Device {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    input: ID3D11Buffer,
    source: ID3D11ShaderResourceView,
    coords: ID3D11Buffer,
    axes: ID3D11ShaderResourceView,
    norm: ID3D11ShaderResourceView,
    sampler: [ID3D11ComputeShader; 2],
    workspace: Workspace,
    output: ID3D11Buffer,
    result: ID3D11UnorderedAccessView,
    staging: ID3D11Buffer,
    parameters: ID3D11Buffer,
    #[cfg(all(test, feature = "ocr-directml"))]
    pub verified_values: usize,
    #[cfg(all(test, feature = "ocr-directml"))]
    pub dispatches: usize,
}

pub struct Network {
    weights: ID3D11ShaderResourceView,
    kernels: Vec<ID3D11ComputeShader>,
}

enum Readback {
    Probabilities,
    Tokens,
    #[cfg(all(test, feature = "ocr-directml"))]
    Verification,
}

#[derive(Clone, Debug)]
pub struct Dispatch {
    pub kernel: usize,
    pub groups: [u32; 3],
    pub args: [u32; 16],
}

fn buffer(
    device: &ID3D11Device,
    count: usize,
    stride: u32,
    bind: D3D11_BIND_FLAG,
    data: Option<&[u8]>,
) -> Result<ID3D11Buffer> {
    let len = u32::try_from(count)?
        .checked_mul(stride)
        .filter(|&n| n != 0)
        .ok_or("invalid OCR buffer size")?;
    let mut desc = D3D11_BUFFER_DESC {
        ByteWidth: len,
        BindFlags: bind.0 as _,
        ..Default::default()
    };
    if bind.0 == 0 {
        desc.Usage = D3D11_USAGE_STAGING;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as _;
    } else if bind != D3D11_BIND_CONSTANT_BUFFER {
        desc.MiscFlags = D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as _;
        desc.StructureByteStride = stride;
    }
    if let Some(init) = data {
        if init.len() != len as usize {
            return Err("incorrect OCR weights length".into());
        }
        desc.Usage = D3D11_USAGE_IMMUTABLE;
    }
    let init = data.map(|s| D3D11_SUBRESOURCE_DATA {
        pSysMem: s.as_ptr().cast(),
        ..Default::default()
    });
    let mut out = None;
    // SAFETY: initial data, if present, has precisely the requested byte count.
    unsafe {
        device.CreateBuffer(&desc, init.as_ref().map(std::ptr::from_ref), Some(&mut out))?;
    }
    out.ok_or_else(|| "missing OCR buffer".into())
}

fn prefix(words: usize) -> D3D11_BOX {
    // Buffer construction checked the whole capacity, and run checks this prefix.
    D3D11_BOX {
        right: (words * 4) as u32,
        bottom: 1,
        back: 1,
        ..Default::default()
    }
}

fn uav(device: &ID3D11Device, buffer: &ID3D11Buffer) -> Result<ID3D11UnorderedAccessView> {
    let mut out = None;
    unsafe {
        device.CreateUnorderedAccessView(buffer, None, Some(&mut out))?;
    }
    out.ok_or_else(|| "missing OCR output view".into())
}

impl Device {
    #[cfg(all(test, feature = "ocr-directml"))]
    pub(in crate::native_ocr) fn mapped_tiles(&self) -> Option<u32> {
        self.workspace.mapped_tiles()
    }

    pub fn new() -> Result<Self> {
        let mut dev = None;
        let mut ctx = None;
        // SAFETY: D3D11 returns owned interfaces. There is no software adapter or
        // WARP fallback. The immediate context belongs to the OCR worker only.
        unsafe {
            let factory: IDXGIFactory6 = CreateDXGIFactory1()?;
            let adapter: IDXGIAdapter1 =
                factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE)?;
            if adapter.GetDesc1()?.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                return Err("no hardware OCR adapter".into());
            }
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                None,
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )?;
        }
        let device = dev.ok_or("missing OCR device")?;
        let context = ctx.ok_or("missing OCR context")?;
        let srv = |b: &ID3D11Buffer| -> Result<_> {
            let mut out = None;
            unsafe {
                device.CreateShaderResourceView(b, None, Some(&mut out))?;
            }
            out.ok_or_else(|| "missing OCR input view".into())
        };
        // A dynamic typed buffer permits a direct write to upload memory.
        // No permanent second copy of the crop in a DEFAULT allocation.
        let (input, source) = {
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: (MAX_PIXELS * 4) as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as _,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as _,
                ..Default::default()
            };
            let view = D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: Common::DXGI_FORMAT_R32_UINT,
                ViewDimension: D3D_SRV_DIMENSION_BUFFER,
                Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D11_BUFFER_SRV {
                        Anonymous1: D3D11_BUFFER_SRV_0 { FirstElement: 0 },
                        Anonymous2: D3D11_BUFFER_SRV_1 {
                            NumElements: MAX_PIXELS as u32,
                        },
                    },
                },
            };
            let (mut input, mut source) = (None, None);
            unsafe {
                device.CreateBuffer(&desc, None, Some(&mut input))?;
                let input = input.ok_or("missing OCR image buffer")?;
                device.CreateShaderResourceView(&input, Some(&view), Some(&mut source))?;
                (input, source.ok_or("missing OCR image view")?)
            }
        };
        let coords = buffer(&device, MAX_AXES, 8, D3D11_BIND_SHADER_RESOURCE, None)?;

        let axes = srv(&coords)?;
        // SAFETY: [f32;4] has no padding. View initialized data as bytes for
        // the synchronous immutable buffer construction only.
        let bytes = unsafe {
            std::slice::from_raw_parts(TABLE.as_ptr().cast(), std::mem::size_of_val(&TABLE))
        };
        let norm = srv(&buffer(
            &device,
            256,
            16,
            D3D11_BIND_SHADER_RESOURCE,
            Some(bytes),
        )?)?;
        let shader = |code: &[u8]| -> Result<_> {
            let mut cs = None;
            unsafe {
                device.CreateComputeShader(code, None, Some(&mut cs))?;
            }
            cs.ok_or_else(|| "missing OCR sampling shader".into())
        };
        let sampler = [
            shader(include_bytes!(concat!(
                env!("OUT_DIR"),
                "/sampleDetector.cso"
            )))?,
            shader(include_bytes!(concat!(env!("OUT_DIR"), "/sampleText.cso")))?,
        ];
        let workspace = Workspace::new(&device, &context)?;
        let output = buffer(
            &device,
            recognizer::OUTPUT * super::super::rows::TOGETHER,
            4,
            D3D11_BIND_UNORDERED_ACCESS,
            None,
        )?;
        let result = uav(&device, &output)?;
        let staging = buffer(&device, detector::OUTPUT, 4, D3D11_BIND_FLAG(0), None)?;
        let parameters = buffer(&device, 16, 4, D3D11_BIND_CONSTANT_BUFFER, None)?;
        Ok(Self {
            device,
            context,
            input,
            source,
            coords,
            axes,
            norm,
            sampler,
            workspace,
            output,
            result,
            staging,
            parameters,
            #[cfg(all(test, feature = "ocr-directml"))]
            verified_values: 0,
            #[cfg(all(test, feature = "ocr-directml"))]
            dispatches: 0,
        })
    }

    pub fn load(&self, weights: &[u8], shaders: &[&[u8]]) -> Result<Network> {
        let w = buffer(
            &self.device,
            weights.len() / 16,
            16,
            D3D11_BIND_SHADER_RESOURCE,
            Some(weights),
        )?;
        let mut view = None;
        let mut kernels = Vec::with_capacity(shaders.len());
        unsafe {
            self.device
                .CreateShaderResourceView(&w, None, Some(&mut view))?;
            for code in shaders {
                let mut cs = None;
                self.device.CreateComputeShader(code, None, Some(&mut cs))?;
                kernels.push(cs.ok_or("missing OCR compute shader")?);
            }
        }
        Ok(Network {
            weights: view.ok_or("missing OCR weights view")?,
            kernels,
        })
    }

    pub fn upload(&self, pixels: &[u8]) -> Result<()> {
        if pixels.is_empty() || pixels.len() % 4 != 0 || pixels.len() > MAX_PIXELS * 4 {
            return Err("invalid OCR crop bytes".into());
        }
        // SAFETY: upload only the initialized prefix of this BGRA card.
        let _upload = telemetry::span("ocr_gpu_upload");
        unsafe {
            let mut dst = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&self.input, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut dst))?;
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), dst.pData.cast::<u8>(), pixels.len());
            self.context.Unmap(&self.input, 0);
        }
        telemetry::bytes("ocr_gpu_upload_bytes", pixels.len());
        Ok(())
    }

    pub(super) fn submit(
        &mut self,
        network: &Network,
        samples: &Samples,
        reference: Option<&[f32]>,
        steps: &[Dispatch],
        output_u32: usize,
        scratch: usize,
    ) -> Result<()> {
        let detection = samples.args[3] == 0;
        let capacity = if detection {
            detector::OUTPUT
        } else {
            recognizer::OUTPUT * super::super::rows::TOGETHER
        };
        if samples.axes.is_empty()
            || samples.axes.len() > MAX_AXES
            || output_u32 == 0
            || output_u32 > capacity
            || steps.is_empty()
            || steps.iter().any(|step| {
                step.kernel >= network.kernels.len()
                    || step.groups.iter().any(|&g| g == 0 || g > 65535)
            })
        {
            return Err("invalid OCR dispatch".into());
        }
        self.workspace.ensure(&self.device, scratch)?;
        let ctx = &self.context;
        // One host-side interval per network, never per layer. Strict input
        // verification inserts extra synchronous copies and is not timed here.
        let _submit = reference.is_none().then(|| {
            telemetry::span(if detection {
                "ocr_gpu_detector_submit"
            } else {
                "ocr_gpu_recognizer_submit"
            })
        });
        // SAFETY: each upload uses a checked byte range, constants are fully
        // initialized, and the output views are unbound before copying back.
        unsafe {
            ctx.UpdateSubresource(
                &self.coords,
                0,
                Some(&prefix(samples.axes.len() * 2)),
                samples.axes.as_ptr().cast(),
                0,
                0,
            );
            ctx.CSSetShaderResources(
                0,
                Some(&[
                    Some(network.weights.clone()),
                    Some(self.source.clone()),
                    Some(self.axes.clone()),
                    Some(self.norm.clone()),
                ]),
            );
            let bind = || {
                ctx.CSSetUnorderedAccessViews(
                    0,
                    2,
                    Some([Some(self.workspace.view.clone()), Some(self.result.clone())].as_ptr()),
                    None,
                )
            };
            let unbind = || ctx.CSSetUnorderedAccessViews(0, 2, Some([None, None].as_ptr()), None);
            bind();
            ctx.CSSetConstantBuffers(0, Some(&[Some(self.parameters.clone())]));
            ctx.UpdateSubresource(
                &self.parameters,
                0,
                None,
                samples.args.as_ptr().cast(),
                0,
                0,
            );
            ctx.CSSetShader(&self.sampler[usize::from(!detection)], None);
            let [x, y, z] = samples.groups;
            ctx.Dispatch(x, y, z);
            #[cfg(all(test, feature = "ocr-directml"))]
            if let Some(reference) = reference {
                unbind();
                self.verify_input(samples, reference)?;
                self.verified_values += reference.len();
                bind();
            }
            #[cfg(not(all(test, feature = "ocr-directml")))]
            let _ = reference;
            for step in steps {
                ctx.UpdateSubresource(&self.parameters, 0, None, step.args.as_ptr().cast(), 0, 0);
                ctx.CSSetShader(&network.kernels[step.kernel], None);
                let [x, y, z] = step.groups;
                ctx.Dispatch(x, y, z);
            }
            #[cfg(all(test, feature = "ocr-directml"))]
            {
                self.dispatches += steps.len() + 1;
            }
            ctx.CSSetShader(None, None);
            ctx.CSSetShaderResources(0, Some(&[None, None, None, None]));
            unbind();
        }
        Ok(())
    }

    pub(super) fn probabilities<R>(
        &self,
        count: usize,
        consume: impl FnOnce(&[u32]) -> Result<R>,
    ) -> Result<R> {
        self.receive(Readback::Probabilities, 0, count, consume)
    }

    pub(in crate::native_ocr) fn tokens(
        &self,
        count: usize,
        classes: usize,
        values: &mut Vec<i32>,
    ) -> Result<()> {
        values.clear();
        self.receive(Readback::Tokens, 0, count, |ids| {
            if ids.iter().any(|&value| value as usize >= classes) {
                return Err("invalid GPU character index".into());
            }
            values.extend(ids.iter().map(|&v| v as i32));
            Ok(())
        })
    }

    fn receive<R>(
        &self,
        kind: Readback,
        start: usize,
        count: usize,
        consume: impl FnOnce(&[u32]) -> Result<R>,
    ) -> Result<R> {
        let (source, capacity, metrics) = match kind {
            Readback::Probabilities => (
                &self.workspace.features,
                self.workspace.active_words(),
                Some(("ocr_gpu_probability_map", "ocr_gpu_probability_bytes")),
            ),
            Readback::Tokens => (
                &self.output,
                recognizer::OUTPUT * super::super::rows::TOGETHER,
                Some(("ocr_gpu_token_map", "ocr_gpu_token_bytes")),
            ),
            #[cfg(all(test, feature = "ocr-directml"))]
            Readback::Verification => (
                &self.workspace.features,
                self.workspace.active_words(),
                None,
            ),
        };
        if count == 0
            || count > detector::OUTPUT
            || start.checked_add(count).is_none_or(|end| end > capacity)
        {
            return Err("invalid OCR readback range".into());
        }
        let ctx = &self.context;
        let region = D3D11_BOX {
            left: (start * 4) as u32,
            ..prefix(start + count)
        };
        // SAFETY: only the active output range is copied to the single staging
        // buffer. The guard unmaps it even if CPU verification rejects a result.
        unsafe {
            ctx.CopySubresourceRegion(&self.staging, 0, 0, 0, 0, source, 0, Some(&region));
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            {
                // Map includes any outstanding GPU wait. Keep CPU validation,
                // region extraction and strict reference copies out of it.
                let _wait = metrics.map(|(name, _)| telemetry::span(name));
                ctx.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            }
            struct MapGuard<'a>(&'a ID3D11DeviceContext, &'a ID3D11Buffer);
            impl Drop for MapGuard<'_> {
                fn drop(&mut self) {
                    unsafe { self.0.Unmap(self.1, 0) }
                }
            }
            let _guard = MapGuard(ctx, &self.staging);
            if let Some((_, name)) = metrics {
                telemetry::bytes(name, count * size_of::<u32>());
            }
            consume(std::slice::from_raw_parts(
                mapped.pData.cast::<u32>(),
                count,
            ))
        }
    }

    // Read back the already sampled data before the first convolution only
    // in the strict test runner. Compare every channel including row padding.
    #[cfg(all(test, feature = "ocr-directml"))]
    fn verify_input(&self, samples: &Samples, cpu: &[f32]) -> Result<()> {
        let detection = samples.args[3] == 0;
        let (stride, height) = (samples.args[1] as usize, samples.args[2] as usize);
        let plane = stride * height;
        let n = samples.groups[2] as usize;
        if cpu.len() != n * 3 * plane {
            return Err("OCR sample shape mismatch".into());
        }
        for row in 0..n {
            let offset = samples.args[5] as usize * 4 + row * plane * 4;
            self.receive(Readback::Verification, offset, if detection {plane} else {plane * 4}, |gpu| {
                for p in 0..plane {
                    for c in 0..3 {
                        let a = if detection {TABLE[((gpu[p] >> (c*8)) & 255) as usize][c].to_bits()} else {gpu[p*4+c]};
                        let b = cpu[(row * 3 + c) * plane + p].to_bits();
                        if a != b {
                            return Err(format!("different OCR sample at ({row},{c},{p}) in {stride} x {height}: {a:x} vs {b:x}").into());
                        }
                    }
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}
