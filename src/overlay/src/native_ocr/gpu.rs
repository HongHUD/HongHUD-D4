//! Optional hardware equipment detection and recognition. The CPU retains the exact
//! component and box rules and never changes a crop or its row stride.
use super::{buckets::bucket, Result};
#[cfg(not(feature = "ocr-compute"))]
use super::{
    buckets::{batch_size, CAPACITIES, LARGE, ROWS, SMALL},
    OcrThreads,
};
#[cfg(feature = "ocr-compute")]
use super::{compute::Models, Batch, RectI, RowPass};
use crate::telemetry::{self, Level};
use ort::environment::Environment;
#[cfg(not(feature = "ocr-compute"))]
use ort::{memory::Allocator, session::IoBinding, value::Tensor};
#[cfg(any(not(feature = "ocr-compute"), all(test, feature = "ocr-directml")))]
use ort::{session::Session, value::TensorRef};
use std::{
    path::Path,
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Arc, Mutex,
    },
    time::Instant,
};

mod recovery;
use recovery::{Failure, Recovery};

#[cfg(not(feature = "ocr-compute"))]
mod detector;
#[cfg(not(feature = "ocr-compute"))]
mod device;
#[cfg(not(feature = "ocr-compute"))]
use device::Device;

#[cfg(not(feature = "ocr-compute"))]
pub(super) struct Tokens {
    pub values: Vec<i32>,
    pub steps: usize,
}

// DirectML is delay-loaded. Use the verified files beside the optional
// executable and keep the references for the same lifetime as the ORT API.
// Missing libraries disable acceleration; never search the working directory.
#[cfg(not(feature = "ocr-compute"))]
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

#[cfg(not(feature = "ocr-compute"))]
struct Bucket {
    rows: usize,
    capacity: usize,
    session: Session,
    binding: IoBinding,
    phases: super::phases::Phases,
    #[cfg(test)]
    completed_calls: usize,
}

#[cfg(not(feature = "ocr-compute"))]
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
        let steps = width.div_ceil(4) / 2;
        let mut values = Vec::with_capacity(n * steps);
        for first in (0..n).step_by(self.rows) {
            if cancelled() {
                if first != 0 {
                    telemetry::count("ocr_gpu_batch_cancelled");
                }
                return Ok(None);
            }
            let count = self.rows.min(n - first);
            let start = first * 144 * width;
            // rows divides six, so first <= 6-rows and width <= capacity.
            let storage = &tensor[start..start + self.rows * 144 * self.capacity];
            self.read(storage, count, width, classes, &mut values)?;
        }
        Ok(Some(Tokens { values, steps }))
    }

    fn read(
        &mut self,
        tensor: &[f32],
        n: usize,
        width: usize,
        classes: usize,
        values: &mut Vec<i32>,
    ) -> Result<()> {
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
        if values.is_empty() {
            // A wide logical batch can require several physical ORT runs.
            telemetry::count("ocr_gpu_batch_submitted");
        }
        let result = {
            let _run = telemetry::span("ocr_gpu_dml_recognizer_run");
            self.session.run_binding(b)?
        };
        #[cfg(test)]
        {
            self.completed_calls += 1;
        }
        let (shape, ids) = result[0].try_extract_tensor::<i32>()?;
        if shape.as_ref() != [self.rows as i64, (cap / 8) as i64] {
            return Err("invalid OCR token dimensions".into());
        }
        telemetry::bytes("ocr_gpu_token_bytes", std::mem::size_of_val(ids));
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
        Ok(())
    }
}

// Construct on one background thread. Concurrent DirectML graph builds
// can fail during driver initialization. The resulting group moves to one
// exclusive worker only after every requested session and binding succeeds.
#[cfg(not(feature = "ocr-compute"))]
struct Models {
    detector: Option<detector::Detector>,
    text: [Bucket; 3],
}
// The receiver owns the only strong reference to its permission to build.
// Releasing an in-flight load prevents publication even if its driver call
// cannot be interrupted. A subsequent request gets a fresh channel.
struct Pending {
    rx: Receiver<std::result::Result<Models, (Failure, String)>>,
    _permit: Arc<()>,
}

#[cfg(feature = "ocr-compute")]
fn build(_: &Environment, assets: &Path, _: Option<&Path>, detection: bool) -> Result<Models> {
    if !detection {
        return Err("compute requires both equipment networks".into());
    }
    Models::load(assets)
}

#[cfg(not(feature = "ocr-compute"))]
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
    load_lock: Arc<Mutex<()>>,
    models: Option<Models>,
    recovery: Recovery,
    card_used_gpu: bool,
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
    probability_bytes: usize,
    #[cfg(test)]
    verified_pixels: usize,
    #[cfg(all(test, feature = "ocr-compute"))]
    token_readbacks: usize,
}

impl Pipeline {
    pub(super) fn deferred(environment: Environment, assets: &Path) -> Self {
        Self {
            source: Some((environment, assets.to_path_buf())),
            ..Default::default()
        }
    }

    pub(super) fn prepare(&mut self) {
        if self.pending.is_some() || self.models.is_some() || !self.recovery.ready(Instant::now()) {
            return;
        }
        let Some((env, assets)) = self.source.clone() else {
            return;
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let permit = Arc::new(());
        let requested = Arc::downgrade(&permit);
        let lock = self.load_lock.clone();
        let loader = std::thread::Builder::new()
            .name("ocr-gpu-load".into())
            .spawn(move || {
                crate::background::lower_priority();
                // Don't build two generations concurrently if highlighter
                // settings change while the driver is still compiling.
                let Ok(_serial) = lock.lock() else { return };
                if requested.strong_count() == 0 {
                    return;
                }
                let _load = telemetry::span("ocr_gpu_prepare");
                let result = build(&env, &assets, None, true)
                    .map_err(|e| (Failure::classify(e.as_ref(), false), e.to_string()));
                let _ = tx.send(result);
            });
        if loader.is_err() {
            self.record_failure(Failure::Transient);
            telemetry::count("ocr_gpu_thread_failed");
            return;
        }
        if matches!(self.recovery, Recovery::Retry { .. }) {
            telemetry::count("ocr_gpu_retry_started");
        }
        self.pending = Some(Pending {
            rx,
            _permit: permit,
        });
    }

    pub(super) fn release(&mut self) {
        self.recovery.release();
        self.card_used_gpu = false;
        if self.pending.take().is_some() || self.models.is_some() {
            self.models = None;
            telemetry::count("ocr_gpu_release");
        }
    }

    #[cfg(all(test, feature = "ocr-directml"))]
    pub(super) fn wait_for_preparation(&mut self) -> Result<()> {
        // Measure the real loader, not a warm-up inference. Only the test
        // harness may wait and it accounts this interval as startup.
        self.prepare();
        let rx = self.pending.take().ok_or("no GPU loader")?;
        self.models = Some(rx.rx.recv()?.map_err(|(_, reason)| reason)?);
        self.strict = true;
        Ok(())
    }

    // Poll once per card. Never wait for compilation, or change the
    // execution path between rows because another thread became ready.
    pub(super) fn begin_card(&mut self) {
        self.card_used_gpu = false;
        let Some(rx) = self.pending.as_ref() else {
            return;
        };
        let result = match rx.rx.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err((Failure::Permanent, "GPU loader exited".to_owned()))
            }
        };
        self.pending = None;
        match result {
            Ok(models) => {
                self.models = Some(models);
                telemetry::count("ocr_gpu_ready");
            }
            Err((failure, error)) => {
                self.record_failure(failure);
                telemetry::event(Level::Warn, "ocr_gpu_load_failed", error);
            }
        }
    }

    pub(super) fn completed_card(&mut self) {
        // A CPU-only fallback, an ineligible crop or an expired card cannot
        // establish that the replacement device is healthy.
        if self.card_used_gpu && self.models.is_some() && self.recovery.completed_card() {
            telemetry::count("ocr_gpu_recovered");
        }
        self.prepare();
    }

    #[cfg(not(feature = "ocr-compute"))]
    pub(super) fn detector_capacity(&self, w: usize, h: usize) -> Option<usize> {
        self.models.as_ref()?.detector.as_ref()?;
        super::detector_layout::supported(w, h).then_some(super::detector_layout::CAPACITY)
    }

    #[cfg(feature = "ocr-compute")]
    pub(super) fn upload(&mut self, pixels: &[u8], size: (usize, usize)) -> Result<()> {
        if let Some(models) = &mut self.models {
            if let Err(err) = models.upload(pixels, size) {
                self.fallback(err)?;
            }
        }
        Ok(())
    }

    #[cfg(feature = "ocr-compute")]
    pub(super) fn can_detect(&self, size: (usize, usize)) -> bool {
        self.models.as_ref().is_some_and(|m| m.supports(size))
    }

    #[cfg(feature = "ocr-compute")]
    pub(super) fn can_read(&self, n: usize, width: usize) -> bool {
        bucket(n, width).is_some() && self.models.as_ref().is_some_and(|m| m.has_frame())
    }

    #[cfg(feature = "ocr-compute")]
    pub(super) fn verifying(&self) -> bool {
        #[cfg(test)]
        {
            self.verify
        }
        #[cfg(not(test))]
        {
            false
        }
    }

    fn record_failure(&mut self, failure: Failure) {
        self.models = None;
        self.recovery.failed(failure, Instant::now());
        match self.recovery {
            Recovery::Disabled => self.source = None,
            Recovery::Exhausted => telemetry::count("ocr_gpu_retry_exhausted"),
            Recovery::Ready | Recovery::Retry { .. } => {}
        }
        #[cfg(test)]
        {
            self.failed = true;
        }
    }

    fn fallback(&mut self, error: Box<dyn std::error::Error>) -> Result<()> {
        #[cfg(test)]
        if self.strict {
            return Err(error);
        }
        self.record_failure(Failure::classify(error.as_ref(), true));
        telemetry::event(Level::Warn, "ocr_gpu_fallback", error);
        Ok(())
    }

    pub(super) fn detect(
        &mut self,
        #[cfg(not(feature = "ocr-compute"))] storage: &[f32],
        #[cfg(feature = "ocr-compute")] region: RectI,
        #[cfg(feature = "ocr-compute")] reference: Option<&[f32]>,
        size: (usize, usize),
        consume: impl FnOnce(&[f32], usize, bool) -> Result<bool>,
    ) -> Result<bool> {
        #[cfg(not(feature = "ocr-compute"))]
        let Some(detector) = self.models.as_mut().and_then(|m| m.detector.as_mut()) else {
            return Ok(false);
        };
        #[cfg(test)]
        let verify = self.verify;
        #[cfg(not(test))]
        let verify = false;
        let read = |map: &[f32], pitch| consume(map, pitch, verify);
        #[cfg(not(feature = "ocr-compute"))]
        let outcome = detector.run(storage, size, read);
        #[cfg(feature = "ocr-compute")]
        let outcome = self
            .models
            .as_mut()
            .ok_or("no GPU detector")?
            .detect(region, size, reference, read);
        match outcome {
            Ok(consumed) => {
                #[cfg(test)]
                {
                    self.detections += 1;
                    #[cfg(feature = "ocr-compute")]
                    let pixels = size.0 * size.1;
                    #[cfg(not(feature = "ocr-compute"))]
                    let pixels = super::detector_layout::W * super::detector_layout::H;
                    self.probability_bytes += pixels * size_of::<f32>();
                    if verify && consumed {
                        self.verified_pixels += size.0 * size.1;
                    }
                }
                self.card_used_gpu |= consumed;
                if !consumed {
                    telemetry::count("ocr_gpu_detect_cancelled");
                }
                telemetry::count("ocr_gpu_detect");
                Ok(true)
            }
            Err(error) => {
                self.fallback(error)?;
                Ok(false)
            }
        }
    }

    fn completed_batch(&mut self, _index: usize, _positions: usize) {
        self.card_used_gpu = true;
        #[cfg(test)]
        {
            self.runs[_index] += 1;
            self.positions += _positions;
        }
        telemetry::count("ocr_gpu_batch");
    }

    #[cfg(not(feature = "ocr-compute"))]
    pub(super) fn storage_len(&self, n: usize, width: usize) -> Option<usize> {
        let model = &self.models.as_ref()?.text[bucket(n, width)?];
        Some(ROWS * 3 * 48 * model.capacity)
    }

    #[cfg(not(feature = "ocr-compute"))]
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
        #[cfg(test)]
        let previous = models.text[idx].completed_calls;
        let outcome = models.text[idx].batch(tensor, n, width, classes, cancelled);
        #[cfg(test)]
        {
            self.calls[idx] += models.text[idx].completed_calls - previous;
        }
        match outcome {
            Ok(None) => Ok(None),
            Ok(Some(tokens)) => {
                self.completed_batch(idx, tokens.values.len());
                Ok(Some(tokens))
            }
            Err(error) => {
                self.fallback(error)?;
                Ok(None)
            }
        }
    }

    #[cfg(feature = "ocr-compute")]
    pub(super) fn submit(
        &mut self,
        group: Batch<'_>,
        pass: RowPass,
        offset: usize,
        reference: Option<&[f32]>,
    ) -> Result<bool> {
        let models = self.models.as_mut().ok_or("no GPU recognizer")?;
        if let Err(error) = models.submit(group, pass, offset, reference) {
            self.fallback(error)?;
            return Ok(false);
        }
        #[cfg(test)]
        {
            let idx = bucket(group.rows.len(), group.stride).ok_or("invalid GPU batch")?;
            self.calls[idx] += 1;
        }
        telemetry::count("ocr_gpu_batch_submitted");
        Ok(true)
    }

    #[cfg(feature = "ocr-compute")]
    pub(super) fn collect(
        &mut self,
        groups: &[Batch<'_>],
        classes: usize,
        values: &mut Vec<i32>,
    ) -> Result<bool> {
        let count = groups.iter().map(|g| g.positions()).sum();
        let models = self.models.as_ref().ok_or("no GPU recognizer")?;
        let result = models.device.tokens(count, classes, values);
        self.finish_readback(groups, result)
    }

    #[cfg(feature = "ocr-compute")]
    fn finish_readback(&mut self, groups: &[Batch<'_>], result: Result<()>) -> Result<bool> {
        // All batches in this prefix depend on the same readback.
        // A failed Map or invalid token completes none of them.
        if let Err(error) = result {
            self.fallback(error)?;
            return Ok(false);
        }
        #[cfg(test)]
        {
            self.token_readbacks += 1;
        }
        for &group in groups {
            let idx = bucket(group.rows.len(), group.stride).ok_or("invalid GPU batch")?;
            self.completed_batch(idx, group.positions());
        }
        Ok(true)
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
        steps: usize,
        values: &[i32],
    ) -> Result<()> {
        if self.verify {
            let input = TensorRef::from_array_view((shape, tensor))?;
            let result = cpu.run(ort::inputs![input])?;
            let (dims, scores) = result[0].try_extract_tensor::<f32>()?;
            if dims.as_ref() != [shape[0] as i64, steps as i64, classes as i64]
                || !scores
                    .chunks_exact(classes)
                    .map(|row| super::winner(row) as i32)
                    .eq(values.iter().copied())
            {
                return Err("CPU and GPU OCR tokens differ".into());
            }
            self.checked_positions += values.len();
        }
        Ok(())
    }

    #[cfg(all(test, feature = "ocr-directml"))]
    pub(super) fn finish(&mut self, profile: bool) -> serde_json::Value {
        #[cfg(not(feature = "ocr-compute"))]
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
        #[cfg(feature = "ocr-compute")]
        {
            let _ = profile;
            let device = self.models.as_ref().map(|m| &m.device);
            return serde_json::json!({"backend":"d3d11","batches":self.runs,"calls":self.calls,"positions":self.positions,
                "mappedTiles":device.and_then(|d| d.mapped_tiles()),
                "checkedPositions":self.checked_positions,"detectorRuns":self.detections,"checkedPixels":self.verified_pixels,
                "failed": self.failed,"ready":self.models.is_some(), "loading":self.pending.is_some(),
                "bytes":self.positions*4,"probabilityBytes":self.probability_bytes,
                "tokenReadbacks":self.token_readbacks,"dispatches":device.map_or(0, |d| d.dispatches),
                "checkedValues":device.map_or(0,|d| d.verified_values)});
        }
        #[cfg(not(feature = "ocr-compute"))]
        serde_json::json!({"batches":self.runs,"calls":self.calls,"positions":self.positions,
            "checkedPositions":self.checked_positions,"detectorRuns":self.detections,"checkedPixels":self.verified_pixels,
            "failed":self.failed, "ready":self.models.is_some(), "loading":self.pending.is_some(),
            "probabilityBytes":self.probability_bytes,
            "bytes":self.calls.iter().zip(CAPACITIES).map(|(n,c)|n*batch_size(c)*(c/8)*4).sum::<usize>()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_loader_cannot_override_a_later_request() {
        let mut pipeline = Pipeline::default();
        let (old, rx) = mpsc::sync_channel(1);
        let permit = Arc::new(());
        let requested = Arc::downgrade(&permit);
        pipeline.pending = Some(Pending {
            rx,
            _permit: permit,
        });
        pipeline.release();
        assert!(requested.upgrade().is_none());
        let (new, rx) = mpsc::sync_channel(1);
        pipeline.pending = Some(Pending {
            rx,
            _permit: Arc::new(()),
        });
        assert!(old
            .send(Err((Failure::Permanent, "released".into())))
            .is_err());
        assert!(new
            .send(Err((Failure::Transient, "unavailable".into())))
            .is_ok());
        pipeline.begin_card();
        assert!(pipeline.pending.is_none());
        assert!(matches!(
            pipeline.recovery,
            Recovery::Retry { failures: 1, .. }
        ));
        // Finishing the CPU fallback must not erase the retry count.
        pipeline.completed_card();
        assert!(matches!(
            pipeline.recovery,
            Recovery::Retry { failures: 1, .. }
        ));
        pipeline.release();
        assert_eq!(pipeline.recovery, Recovery::Ready);
    }

    #[cfg(feature = "ocr-compute")]
    #[test]
    fn only_validated_readbacks_complete_submitted_batches() {
        // Only slice lengths and tensor strides enter the accounting. No
        // image data or coordinates are consumed and no device is created.
        let rows = [RectI::default(); 6];
        let groups = [
            Batch {
                rows: &rows,
                stride: 320,
            },
            Batch {
                rows: &rows[..2],
                stride: 641,
            },
            Batch {
                rows: &rows[..1],
                stride: 1280,
            },
        ];
        let mut pipeline = Pipeline::default();
        let failed = windows::core::Error::from_hresult(
            windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED,
        );
        assert!(!pipeline
            .finish_readback(&groups, Err(failed.into()))
            .unwrap());
        assert_eq!(pipeline.runs, [0; 3]);
        assert_eq!((pipeline.positions, pipeline.token_readbacks), (0, 0));
        assert!(!pipeline.card_used_gpu);
        assert!(matches!(pipeline.recovery, Recovery::Retry { .. }));

        pipeline.release();
        // A cancellation can leave only the submitted prefix to drain.
        assert!(pipeline.finish_readback(&groups[..2], Ok(())).unwrap());
        assert_eq!(pipeline.runs, [1, 1, 0]);
        assert_eq!((pipeline.positions, pipeline.token_readbacks), (400, 1));
        assert!(pipeline.card_used_gpu);
        pipeline.strict = true;
        assert!(pipeline
            .finish_readback(&groups, Err("invalid token".into()))
            .is_err());
        assert_eq!(pipeline.runs, [1, 1, 0]);
        assert_eq!((pipeline.positions, pipeline.token_readbacks), (400, 1));
    }
}

#[cfg(all(test, feature = "ocr-directml"))]
#[test]
#[ignore = "requires a verified GPU stage and signed matching runtime beside the test binary"]
fn retire_loading_and_ready_models_then_reopen() -> Result<()> {
    use std::path::PathBuf;
    let assets = PathBuf::from(std::env::var_os("D4_REAL_OCR").ok_or("missing staged weights")?);
    let runtime = std::env::current_exe()?.with_file_name("onnxruntime.dll");
    let env = ort::init_from(runtime)?.build()?;
    let mut pipeline = Pipeline::deferred(env, &assets);
    pipeline.prepare();
    assert!(pipeline.pending.is_some());
    pipeline.release();
    pipeline.begin_card();
    assert!(pipeline.pending.is_none() && pipeline.models.is_none());
    for _ in 0..2 {
        pipeline.wait_for_preparation()?;
        assert!(pipeline.models.is_some());
        pipeline.prepare();
        assert!(pipeline.pending.is_none());
        pipeline.release();
        pipeline.release();
        assert!(pipeline.pending.is_none() && pipeline.models.is_none());
    }
    Ok(())
}
