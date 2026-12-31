//! One stable UAV for both OCR graphs. Grow only the physical backing for
//! newly needed tiles, without keeping successive copies of the buffer.
use super::{buffer, uav, Result, SCRATCH};
use crate::telemetry;
use windows::{core::Interface, Win32::Graphics::Direct3D11::*};

const VECTOR_BYTES: usize = 16;
const TILE_BYTES: u32 = 64 * 1024;
const fn tiles(vectors: usize) -> u32 {
    (vectors * VECTOR_BYTES).div_ceil(TILE_BYTES as usize) as u32
}

pub(super) struct Workspace {
    pub(super) view: ID3D11UnorderedAccessView,
    pub(super) features: ID3D11Buffer,
    pages: Option<Pages>,
    active: usize,
}

struct Pages {
    context: ID3D11DeviceContext2,
    pool: ID3D11Buffer,
    mapped: u32,
}

impl Workspace {
    pub(super) fn new(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<Self> {
        #[cfg(all(test, feature = "ocr-directml"))]
        if std::env::var_os("D4_OCR_PROBE_FIXED").is_some() {
            return Self::fixed(device);
        }
        // The same FP32 kernels also work on systems lacking D3D11.2 or
        // support for tiled structured buffers. Do not retry every card.
        Self::tiled(device, context).or_else(|_| Self::fixed(device))
    }

    fn fixed(device: &ID3D11Device) -> Result<Self> {
        let features = buffer(
            device,
            SCRATCH,
            VECTOR_BYTES as u32,
            D3D11_BIND_UNORDERED_ACCESS,
            None,
        )?;
        let view = uav(device, &features)?;
        telemetry::count("ocr_gpu_workspace_fixed");
        Ok(Self {
            view,
            features,
            pages: None,
            active: 0,
        })
    }

    fn tiled(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<Self> {
        let context: ID3D11DeviceContext2 = context.cast()?;
        let dev: ID3D11Device2 = device.cast()?;
        let mut options = D3D11_FEATURE_DATA_D3D11_OPTIONS1::default();
        // SAFETY: the structure type and byte count match the feature query.
        unsafe {
            dev.CheckFeatureSupport(
                D3D11_FEATURE_D3D11_OPTIONS1,
                std::ptr::from_mut(&mut options).cast(),
                size_of_val(&options) as u32,
            )?;
        }
        if options.TiledResourcesTier.0 < D3D11_TILED_RESOURCES_TIER_1.0 {
            return Err("no tiled buffer support".into());
        }
        let create = |desc: D3D11_BUFFER_DESC| -> Result<ID3D11Buffer> {
            let mut out = None;
            unsafe {
                device.CreateBuffer(&desc, None, Some(&mut out))?;
            }
            out.ok_or_else(|| "missing tiled OCR buffer".into())
        };
        let features = create(D3D11_BUFFER_DESC {
            ByteWidth: (SCRATCH * VECTOR_BYTES) as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32,
            MiscFlags: (D3D11_RESOURCE_MISC_TILED | D3D11_RESOURCE_MISC_BUFFER_STRUCTURED).0 as u32,
            StructureByteStride: VECTOR_BYTES as u32,
            ..Default::default()
        })?;
        let view = uav(device, &features)?;
        let mut total = 0;
        unsafe {
            dev.GetResourceTiling(
                &features,
                Some(&mut total),
                None,
                None,
                None,
                0,
                std::ptr::null_mut(),
            );
        }
        if total != tiles(SCRATCH) {
            return Err("unexpected OCR tile count".into());
        }
        let pool = create(D3D11_BUFFER_DESC {
            ByteWidth: TILE_BYTES,
            Usage: D3D11_USAGE_DEFAULT,
            MiscFlags: D3D11_RESOURCE_MISC_TILE_POOL.0 as u32,
            ..Default::default()
        })?;
        // Tier 1 must never see a null tile. Pool tile zero covers only the
        // unused tail. No live tensor is allowed to read it or write to it.
        let pages = Pages {
            context,
            pool,
            mapped: 0,
        };
        pages.map(
            &features,
            total,
            0,
            D3D11_TILE_RANGE_REUSE_SINGLE_TILE.0 as u32,
        )?;
        telemetry::count("ocr_gpu_workspace_tiled");
        Ok(Self {
            view,
            features,
            pages: Some(pages),
            active: 0,
        })
    }

    pub(super) fn ensure(&mut self, device: &ID3D11Device, required: usize) -> Result<()> {
        if !(1..=SCRATCH).contains(&required) {
            return Err("invalid OCR workspace extent".into());
        }
        if let Some(pages) = &mut self.pages {
            if pages.grow(&self.features, tiles(required)).is_err() {
                // No dispatch for this batch yet. The old UAV is unbound,
                // and accumulated tokens live in a separate buffer. A device
                // removal or a failed fixed allocation takes the CPU path.
                unsafe {
                    device.GetDeviceRemovedReason()?;
                }
                *self = Self::fixed(device)?;
            }
        }
        self.active = required;
        Ok(())
    }

    pub(super) fn active_words(&self) -> usize {
        self.active * 4
    }

    #[cfg(all(test, feature = "ocr-directml"))]
    pub(super) fn mapped_tiles(&self) -> Option<u32> {
        self.pages.as_ref().map(|p| p.mapped)
    }
}

impl Pages {
    fn grow(&mut self, features: &ID3D11Buffer, required: u32) -> Result<()> {
        if required <= self.mapped {
            return Ok(());
        }
        let bytes = u64::from(required + 1) * u64::from(TILE_BYTES);
        unsafe {
            self.context.ResizeTilePool(&self.pool, bytes)?;
        }
        self.map(features, required - self.mapped, self.mapped + 1, 0)?;
        self.mapped = required;
        telemetry::bytes("ocr_gpu_workspace_grow_bytes", bytes as usize);
        Ok(())
    }

    fn map(&self, features: &ID3D11Buffer, count: u32, offset: u32, flag: u32) -> Result<()> {
        let start = D3D11_TILED_RESOURCE_COORDINATE {
            X: self.mapped,
            ..Default::default()
        };
        let region = D3D11_TILE_REGION_SIZE {
            NumTiles: count,
            ..Default::default()
        };
        // SAFETY: one linear buffer region and one range, with live inputs
        // for the entire call. Default ordering preserves earlier dispatches.
        unsafe {
            self.context.UpdateTileMappings(
                features,
                1,
                Some(&start),
                Some(&region),
                &self.pool,
                1,
                Some(&flag),
                Some(&offset),
                Some(&count),
                0,
            )?;
        }
        Ok(())
    }
}
