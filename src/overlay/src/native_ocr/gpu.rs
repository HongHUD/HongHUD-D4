//! DirectML equipment detection and recognition. The CPU retains the exact
//! component and box rules and never changes a crop or its row stride.
use super::{OcrThreads, Result};
use crate::telemetry::{self, Level};
use ort::{
    environment::Environment,
    memory::Allocator,
    session::{IoBinding, Session},
    value::{Tensor, TensorRef},
};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use super::buckets::{batch_size, bucket, CAPACITIES, LARGE, ROWS, SMALL};
mod detector;
mod device;
use device::Device;

pub(super) struct Tokens {
    pub values: Vec<i32>,
    pub steps: usize,
}

// DirectML is delay-loaded. Use the verified files beside the optional
// executable and keep the references for the same lifetime as the ORT API.
// Missing libraries disable acceleration; never search the working directory.
fn local_runtime() -> Result<()> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, sync::OnceLock};
    use windows::{core::HSTRING, Win32::System::LibraryLoader::*};

    static READY: OnceLock<bool> = OnceLock::new();
    let activate = || -> Result<()> {
        for file in ["onnxruntime_providers_shared.dll", "DirectML.dll"] {
            let path = std::env::current_exe()?.with_file_name(file);
            let mut actual = vec![0u16; 32768];
            let n = unsafe {
                let handle = LoadLibraryExW(
                    &HSTRING::from(path.as_os_str()),
                    None,
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
                )?;
                let loaded = GetModuleHandleW(&HSTRING::from(file))?;
                if loaded != handle {
                    return Err("unexpected OCR module".into());
                }
                GetModuleFileNameW(handle, &mut actual) as usize
            };
            if n == 0
                || n == actual.len()
                || PathBuf::from(OsString::from_wide(&actual[..n])).canonicalize()?
                    != path.canonicalize()?
            {
                return Err("unexpected OCR module location".into());
            }
        }
        Ok(())
    };
    if *READY.get_or_init(|| activate().is_ok()) {
        Ok(())
    } else {
        Err("local DirectML runtime unavailable".into())
    }
}

struct Bucket {
    rows: usize,
    capacity: usize,
    session: Session,
    binding: IoBinding,
    phases: super::phases::Phases,
    #[cfg(test)]
    completed_calls: usize,
}

impl Bucket {
    fn load(
        assets: &Path,
        capacity: usize,
        profile: Option<&Path>,
        device: &Device,
    ) -> Result<Self> {
        let mut options = device.options(profile.map(|p| p.join(format!("gpu{capacity}"))))?;
        let session = options.commit_from_file(assets.join(format!("tiny_rec_{capacity}.onnx")))?;
        let mut binding = session.create_binding()?;
        let rows = batch_size(capacity);
        // Only top-1 indices cross the output boundary. Keep a single fixed
        // host allocation per graph, including the final short batch.
        binding.bind_output(
            "tokens",
            Tensor::<i32>::new(&Allocator::default(), [rows, capacity / 8])?,
        )?;
        Ok(Self {
            rows,
            capacity,
            session,
            binding,
            phases: Default::default(),
            #[cfg(test)]
            completed_calls: 0,
        })
    }

    // Keep the original six-row logical batch and its stride. Only the
    // widest graph processes two consecutive rows per dispatch. No copying
    // or resampling, and no partial text escapes an error or cancellation.
    fn batch(
        &mut self,
        tensor: &[f32],
        n: usize,
        width: usize,
        classes: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Tokens>> {
        if n <= self.rows {
            let storage = &tensor[..self.rows * 144 * self.capacity];
            return self.read(storage, n, width, classes).map(Some);
        }
        let steps = width.div_ceil(4) / 2;
        let mut values = Vec::with_capacity(n * steps);
        for first in (0..n).step_by(self.rows) {
            if cancelled() {
                return Ok(None);
            }
            let count = self.rows.min(n - first);
            let start = first * 144 * width;
            // rows divides six, so first <= 6-rows and width <= capacity.
            let storage = &tensor[start..start + self.rows * 144 * self.capacity];
            let part = self.read(storage, count, width, classes)?;
            values.extend_from_slice(&part.values);
        }
        Ok(Some(Tokens { values, steps }))
    }

    fn read(&mut self, tensor: &[f32], n: usize, width: usize, classes: usize) -> Result<Tokens> {
        let cap = self.capacity;
        let w4 = width.div_ceil(4);
        let steps = w4 / 2;
        let mut masks = [0f32; LARGE / 2 + LARGE / 4 + LARGE / 8];
        let scale = [(cap / 4) as f32 / w4 as f32];
        let b = &mut self.binding;
        if cap == SMALL {
            let x = TensorRef::from_array_view(([n, 3, 48, width], tensor))?;
            b.bind_input("x", &x)?;
        } else {
            let input_len = self
                .phases
                .prepare(n, width, cap)
                .ok_or("invalid OCR shape")?;
            if tensor.len() != self.rows * 3 * 48 * cap || input_len > tensor.len() {
                return Err("invalid OCR capacity".into());
            }
            b.bind_input(
                "storage",
                &*TensorRef::from_array_view(([tensor.len()], tensor))?,
            )?;
            b.bind_input(
                "base",
                &*TensorRef::from_array_view((
                    [self.rows, 12, 24, 1],
                    &self.phases.base[..self.rows * 12 * 24],
                ))?,
            )?;
            let dims = [1, 12, 1, cap / 2];
            b.bind_input(
                "dx",
                &*TensorRef::from_array_view((dims, self.phases.dx.as_slice()))?,
            )?;
            b.bind_input(
                "phase",
                &*TensorRef::from_array_view((dims, self.phases.phase.as_slice()))?,
            )?;
            let valid = width.div_ceil(2);
            let mut offset = 0;
            for (name, len, take) in [
                ("mask2", cap / 2, valid),
                ("mask4", cap / 4, w4),
                ("mask8", cap / 8, steps),
            ] {
                masks[offset..offset + take].fill(1.);
                b.bind_input(
                    name,
                    &*TensorRef::from_array_view(([1, 1, 1, len], &masks[offset..offset + len]))?,
                )?;
                offset += len;
            }
            b.bind_input(
                "scale",
                &*TensorRef::from_array_view(([1, 1, 1, 1], &scale[..]))?,
            )?;
        }
        let result = self.session.run_binding(b)?;
        #[cfg(test)]
        {
            self.completed_calls += 1;
        }
        let (shape, ids) = result[0].try_extract_tensor::<i32>()?;
        if shape.as_ref() != [self.rows as i64, (cap / 8) as i64] {
            return Err("invalid OCR token dimensions".into());
        }
        let mut values = Vec::with_capacity(n * steps);
        for row in ids.chunks_exact(cap / 8).take(n) {
            if row[..steps]
                .iter()
                .any(|&id| id < 0 || id as usize >= classes)
            {
                return Err("invalid OCR character index".into());
            }
            values.extend_from_slice(&row[..steps]);
        }
        drop(result);
        b.clear_inputs();
        Ok(Tokens { values, steps })
    }
}

// Construct on one background thread. Concurrent DirectML graph builds
// can fail during driver initialization. The resulting group moves to one
// exclusive worker only after every requested session and binding succeeds.
struct Models {
    detector: Option<detector::Detector>,
    text: [Bucket; 3],
}
type Pending = Receiver<std::result::Result<Models, String>>;

fn build(
    env: &Environment,
    assets: &Path,
    profile: Option<&Path>,
    detection: bool,
) -> Result<Models> {
    let detector = if detection {
        let device = Device::new(env, false)?;
        Some(detector::Detector::load(assets, profile, &device)?)
    } else {
        None
    };
    let device = Device::new(env, true)?;
    let load = |i| Bucket::load(assets, CAPACITIES[i], profile, &device);
    let text = [load(0)?, load(1)?, load(2)?];
    Ok(Models { detector, text })
}

#[derive(Default)]
pub(super) struct Pipeline {
    source: Option<(Environment, std::path::PathBuf)>,
    pending: Option<Pending>,
    models: Option<Models>,
    #[cfg(test)]
    strict: bool,
    #[cfg(test)]
    runs: [usize; 3],
    #[cfg(test)]
    calls: [usize; 3],
    #[cfg(test)]
    positions: usize,
    #[cfg(test)]
    verify: bool,
    #[cfg(test)]
    checked_positions: usize,
    #[cfg(test)]
    failed: bool,
    #[cfg(test)]
    detections: usize,
    #[cfg(test)]
    verified_pixels: usize,
}

impl Pipeline {
    pub(super) fn deferred(environment: Environment, assets: &Path) -> Self {
        Self {
            source: Some((environment, assets.to_path_buf())),
            ..Default::default()
        }
    }

    pub(super) fn prepare(&mut self) {
        let Some((env, assets)) = self.source.take() else {
            return;
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let loader = std::thread::Builder::new()
            .name("ocr-gpu-load".into())
            .spawn(move || {
                crate::background::lower_priority();
                let _load = telemetry::span("ocr_gpu_prepare");
                let result = build(&env, &assets, None, true).map_err(|e| e.to_string());
                let _ = tx.send(result);
            });
        if loader.is_err() {
            telemetry::count("ocr_gpu_thread_failed");
            return;
        }
        self.pending = Some(rx);
    }

    #[cfg(all(test, feature = "ocr-directml"))]
    pub(super) fn wait_for_preparation(&mut self) -> Result<()> {
        // Measure the real loader, not a warm-up inference. Only the test
        // harness may wait and it accounts this interval as startup.
        self.prepare();
        let rx = self.pending.take().ok_or("no GPU loader")?;
        self.models = Some(rx.recv()??);
        self.strict = true;
        Ok(())
    }

    // Poll once per card. Never wait for compilation, or change the
    // execution path between rows because another thread became ready.
    pub(super) fn begin_card(&mut self) {
        let Some(rx) = self.pending.as_ref() else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("GPU loader exited".to_owned()),
        };
        self.pending = None;
        match result {
            Ok(models) => {
                self.models = Some(models);
                telemetry::count("ocr_gpu_ready");
            }
            Err(error) => {
                #[cfg(test)]
                {
                    self.failed = true;
                }
                telemetry::event(Level::Warn, "ocr_gpu_load_failed", error);
            }
        }
    }

    pub(super) fn detector_capacity(&self, w: usize, h: usize) -> Option<usize> {
        self.models.as_ref()?.detector.as_ref()?;
        super::detector_layout::supported(w, h).then_some(super::detector_layout::CAPACITY)
    }

    pub(super) fn detect(
        &mut self,
        storage: &[f32],
        size: (usize, usize),
        consume: impl FnOnce(&[f32], usize, bool) -> Result<bool>,
    ) -> Result<bool> {
        let Some(detector) = self.models.as_mut().and_then(|m| m.detector.as_mut()) else {
            return Ok(false);
        };
        #[cfg(test)]
        let verify = self.verify;
        #[cfg(not(test))]
        let verify = false;
        match detector.run(storage, size, |map, pitch| consume(map, pitch, verify)) {
            Ok(_consumed) => {
                #[cfg(test)]
                {
                    self.detections += 1;
                    if verify && _consumed {
                        self.verified_pixels += size.0 * size.1;
                    }
                }
                telemetry::count("ocr_gpu_detect");
                Ok(true)
            }
            Err(error) => {
                #[cfg(test)]
                if self.strict {
                    return Err(error);
                }
                self.models = None;
                #[cfg(test)]
                {
                    self.failed = true;
                }
                telemetry::event(Level::Warn, "ocr_gpu_fallback", error);
                Ok(false)
            }
        }
    }

    pub(super) fn storage_len(&self, n: usize, width: usize) -> Option<usize> {
        let model = &self.models.as_ref()?.text[bucket(n, width)?];
        Some(ROWS * 3 * 48 * model.capacity)
    }

    pub(super) fn read(
        &mut self,
        tensor: &[f32],
        n: usize,
        width: usize,
        classes: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Tokens>> {
        let Some(idx) = bucket(n, width) else {
            telemetry::count("ocr_gpu_unhandled_width");
            return Ok(None);
        };
        let Some(models) = self.models.as_mut() else {
            return Ok(None);
        };
        let outcome = models.text[idx].batch(tensor, n, width, classes, cancelled);
        #[cfg(test)]
        {
            self.calls[idx] = models.text[idx].completed_calls;
        }
        match outcome {
            Ok(None) => Ok(None),
            Ok(Some(tokens)) => {
                #[cfg(test)]
                {
                    self.runs[idx] += 1;
                    self.positions += tokens.values.len();
                }
                telemetry::count("ocr_gpu_batch");
                Ok(Some(tokens))
            }
            Err(error) => {
                #[cfg(test)]
                if self.strict {
                    return Err(error);
                }
                // Stop dispatching on a failed device. The caller still
                // owns the original tensor and retries it on the CPU.
                self.models = None;
                #[cfg(test)]
                {
                    self.failed = true;
                }
                telemetry::event(Level::Warn, "ocr_gpu_fallback", error);
                Ok(None)
            }
        }
    }

    #[cfg(all(test, feature = "ocr-directml"))]
    pub(super) fn measured(
        env: &Environment,
        assets: &Path,
        profile: Option<&Path>,
        detection: bool,
    ) -> Result<Self> {
        Ok(Self {
            models: Some(build(env, assets, profile, detection)?),
            strict: true,
            verify: profile.is_some(),
            ..Default::default()
        })
    }

    #[cfg(all(test, feature = "ocr-directml"))]
    pub(super) fn check_tokens(
        &mut self,
        cpu: &mut Session,
        shape: [usize; 4],
        tensor: &[f32],
        classes: usize,
        tokens: &Tokens,
    ) -> Result<()> {
        if self.verify {
            let input = TensorRef::from_array_view((shape, tensor))?;
            let result = cpu.run(ort::inputs![input])?;
            let (dims, scores) = result[0].try_extract_tensor::<f32>()?;
            if dims.as_ref() != [shape[0] as i64, tokens.steps as i64, classes as i64]
                || !scores
                    .chunks_exact(classes)
                    .map(|row| super::winner(row) as i32)
                    .eq(tokens.values.iter().copied())
            {
                return Err("CPU and GPU OCR tokens differ".into());
            }
            self.checked_positions += tokens.values.len();
        }
        Ok(())
    }

    #[cfg(all(test, feature = "ocr-directml"))]
    pub(super) fn finish(&mut self, profile: bool) -> serde_json::Value {
        if profile && self.strict {
            if let Some(detector) = self.models.as_mut().and_then(|m| m.detector.as_mut()) {
                detector.finish();
            }
            for model in self.models.iter_mut().flat_map(|m| m.text.iter_mut()) {
                model
                    .session
                    .end_profiling()
                    .expect("finish GPU recognizer profile");
            }
        }
        serde_json::json!({"batches":self.runs,"calls":self.calls,"positions":self.positions,
            "checkedPositions":self.checked_positions,"detectorRuns":self.detections,"checkedPixels":self.verified_pixels,
            "failed":self.failed, "ready":self.models.is_some(), "loading":self.pending.is_some(),
            "bytes":self.calls.iter().zip(CAPACITIES).map(|(n,c)|n*batch_size(c)*(c/8)*4).sum::<usize>()})
    }
}
