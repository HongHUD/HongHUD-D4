//! Text detection uses its own DirectML allocation policy. Binding sizes
//! are static, but valid row widths and heights always come from this crop.
use super::super::detector_layout::{DetectorLayout, CAPACITY, H, W};
use super::*;

pub(super) struct Detector {
    session: Session,
    binding: IoBinding,
    layout: DetectorLayout,
}

impl Detector {
    #[cfg(all(test, feature = "ocr-directml"))]
    pub(super) fn finish(&mut self) {
        self.session
            .end_profiling()
            .expect("finish GPU detector profile");
    }

    pub(super) fn load(assets: &Path, profile: Option<&Path>, device: &Device) -> Result<Self> {
        let session = device
            .options(profile.map(|p| p.join("gpuDetect")))?
            .commit_from_file(assets.join("tiny_det_gpu.onnx"))?;
        let mut binding = session.create_binding()?;
        binding.bind_output(
            "fetch_name_0",
            Tensor::<f32>::new(&Allocator::default(), [1, 1, H, W])?,
        )?;
        Ok(Self {
            session,
            binding,
            layout: Default::default(),
        })
    }

    pub(super) fn run(
        &mut self,
        storage: &[f32],
        size: (usize, usize),
        consume: impl FnOnce(&[f32], usize) -> Result<bool>,
    ) -> Result<bool> {
        let (w, h) = size;
        let t = &mut self.layout;
        let valid = t.prepare(w, h).ok_or("invalid detector dimensions")?;
        if storage.len() != CAPACITY || valid > storage.len() {
            return Err("invalid detector storage".into());
        }
        let b = &mut self.binding;
        b.bind_input(
            "storage",
            &*TensorRef::from_array_view(([CAPACITY], storage))?,
        )?;
        b.bind_input(
            "base",
            &*TensorRef::from_array_view(([1, 12, H / 2, 1], t.base.as_slice()))?,
        )?;
        b.bind_input(
            "dx",
            &*TensorRef::from_array_view(([1, 12, 1, W / 2], t.dx.as_slice()))?,
        )?;
        b.bind_input(
            "rows",
            &*TensorRef::from_array_view(([1, 1, H / 2, 1], t.rows.as_slice()))?,
        )?;
        b.bind_input(
            "cols",
            &*TensorRef::from_array_view(([1, 1, 1, W / 2], t.cols.as_slice()))?,
        )?;
        b.bind_input(
            "scale",
            &*TensorRef::from_array_view(([1, 1, 1, 1], &t.scale[..]))?,
        )?;
        let result = {
            let _run = telemetry::span("ocr_gpu_dml_detector_run");
            self.session.run_binding(b)?
        };
        let (shape, map) = result[0].try_extract_tensor::<f32>()?;
        if shape.as_ref() != [1, 1, H as i64, W as i64] || map.len() != H * W {
            return Err("invalid detector probability plane".into());
        }
        // DirectML binds a fixed-size CPU output, including inactive columns.
        telemetry::bytes("ocr_gpu_probability_bytes", std::mem::size_of_val(map));
        if map
            .chunks_exact(W)
            .take(h)
            .any(|row| row[..w].iter().any(|v| !v.is_finite()))
        {
            return Err("nonfinite detector output".into());
        }
        // Consume only the live prefix of each row. Do not allocate a
        // second tightly packed copy, or expose unused activations to OCR.
        let consumed = consume(&map[..h * W], W)?;
        drop(result);
        b.clear_inputs();
        Ok(consumed)
    }
}
