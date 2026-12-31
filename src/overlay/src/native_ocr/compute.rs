//! One D3D11 queue and feature allocation for both equipment networks.
//! Input bytes are scoped to one call to read_cancellable. Neither panel OCR
//! nor the default CPU build creates a device or loads the packed weights.
mod detector;
mod device;
mod parameters;
mod recognizer;

use super::{Batch, RectI, Result, RowPass};
use device::{Device, Dispatch, Network};
use parameters::{Samples, MAX_PIXELS};
use std::path::Path;

pub(super) struct Models {
    pub device: Device,
    detector: detector::Detector,
    text: Network,
    samples: Samples,
    steps: Vec<Dispatch>,
    crop: Option<(usize, usize)>,
}

// These tables have no executable commands. Keep graph shapes and scheduling
// in the binary, and refuse weights for a different graph or layout.
fn weights(path: &Path, len: usize, expected: &str) -> Result<Vec<u8>> {
    use std::io::Read;
    use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut data = Vec::with_capacity(len + 1);
    std::fs::File::open(path)?
        .take((len + 1) as u64)
        .read_to_end(&mut data)?;
    if data.len() != len {
        return Err("unexpected OCR weights length".into());
    }
    let mut hash = [0u8; 32];
    // SAFETY: Windows 10+ provides the SHA256 algorithm pseudo-handle. Input
    // is bounded to this model and the output is precisely one digest.
    unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &data, &mut hash).ok()?;
    }
    let actual: String = hash.iter().map(|x| format!("{x:02x}")).collect();
    if actual != expected {
        return Err("unexpected OCR weights digest".into());
    }
    Ok(data)
}

impl Models {
    pub fn load(assets: &Path) -> Result<Self> {
        let det = weights(
            &assets.join("tiny_det_gpu.bin"),
            detector::WEIGHTS,
            "2bdbf4dc45551d307f854e0878d2dfc39344cabf98913e57beb5763c945fa593",
        )?;
        let rec = weights(
            &assets.join("tiny_rec_gpu.bin"),
            recognizer::WEIGHT_BYTES,
            "d185295d6ac36f183bdd2948bb5769fc785cf6fee256a90f6877d9a917334ad3",
        )?;
        let device = Device::new()?;
        let detector = detector::Detector::load(&device, &det)?;
        let text = recognizer::load(&device, &rec)?;
        Ok(Self {
            device,
            detector,
            text,
            samples: Samples::default(),
            // Detection and recognition run serially. Both plans overwrite
            // this host buffer before submission and retain no references.
            steps: Vec::with_capacity(detector::STEPS),
            crop: None,
        })
    }

    pub fn upload(&mut self, pixels: &[u8], size: (usize, usize)) -> Result<()> {
        self.crop = None;
        let (w, h) = size;
        if w.max(h) > u16::MAX as usize || w * h > MAX_PIXELS || pixels.len() != w * h * 4 {
            return Ok(());
        }
        self.device.upload(pixels)?;
        self.crop = Some(size);
        Ok(())
    }

    pub fn supports(&self, size: (usize, usize)) -> bool {
        self.crop.is_some() && detector::supported(size.0, size.1)
    }

    pub fn has_frame(&self) -> bool {
        self.crop.is_some()
    }

    pub fn detect<R>(
        &mut self,
        region: RectI,
        (w, h): (usize, usize),
        reference: Option<&[f32]>,
        consume: impl FnOnce(&[f32], usize) -> Result<R>,
    ) -> Result<R> {
        let crop = self.crop.ok_or("no uploaded equipment crop")?;
        self.samples.prepare(crop, &[region], w, h, None, w * h)?;
        self.detector.run(
            &mut self.device,
            &self.samples,
            reference,
            (w, h),
            &mut self.steps,
            consume,
        )
    }

    pub fn submit(
        &mut self,
        group: Batch<'_>,
        pass: RowPass,
        offset: usize,
        reference: Option<&[f32]>,
    ) -> Result<()> {
        let crop = self.crop.ok_or("no uploaded equipment crop")?;
        self.steps.clear();
        let layout = recognizer::append(&mut self.steps, group.rows.len(), group.stride, offset)?;
        self.samples.prepare(
            crop,
            group.rows,
            group.stride,
            48,
            Some(pass),
            layout.samples,
        )?;
        self.device.submit(
            &self.text,
            &self.samples,
            reference,
            &self.steps,
            layout.output_end,
            layout.scratch,
        )
    }
}
