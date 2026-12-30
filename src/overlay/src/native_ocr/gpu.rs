//! Optional DirectML recognition of equipment text. The CPU detector still
//! owns row geometry. Never change a source crop, a batch or its OCR stride.
use super::{OcrThreads, Result};
use crate::telemetry::{self, Level};
use ort::{
    environment::Environment,
    ep::{directml::PerformancePreference, DirectML},
    memory::Allocator,
    session::{IoBinding, Session},
    value::{Tensor, TensorRef},
};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, SyncSender},
};

use super::buckets::{bucket, CAPACITIES, LARGE, ROWS, SMALL};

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
    capacity: usize,
    session: Session,
    binding: IoBinding,
}

impl Bucket {
    fn load(
        environment: &Environment,
        assets: &Path,
        capacity: usize,
        profile: Option<&Path>,
    ) -> Result<Self> {
        local_runtime()?;
        let ep = DirectML::default()
            .with_performance_preference(PerformancePreference::HighPerformance)
            .build()
            .error_on_failure();
        let mut options = Session::builder(environment)?
            .with_intra_threads(1)?
            .with_thread_manager(OcrThreads)?
            .with_inter_threads(1)?
            .with_memory_pattern(false)?
            .with_parallel_execution(false)?
            .with_config_entry("session.disable_cpu_ep_fallback", "1")?
            .with_execution_providers([ep])?;
        if let Some(path) = profile {
            options = options.with_profiling(path.join(format!("gpu{capacity}")))?;
        }
        let session = options.commit_from_file(assets.join(format!("tiny_rec_{capacity}.onnx")))?;
        let mut binding = session.create_binding()?;
        // Only top-1 indices cross the output boundary. Keep a single fixed
        // host allocation per graph, including the final short batch.
        binding.bind_output(
            "tokens",
            Tensor::<i32>::new(&Allocator::default(), [ROWS, capacity / 8])?,
        )?;
        Ok(Self {
            capacity,
            session,
            binding,
        })
    }

    fn read(&mut self, tensor: &[f32], n: usize, width: usize, classes: usize) -> Result<Tokens> {
        let cap = self.capacity;
        let w4 = width.div_ceil(4);
        let steps = w4 / 2;
        let mut masks = [0f32; LARGE / 2 + LARGE / 4 + LARGE / 8];
        let mut columns = [0i32; LARGE / 2];
        let rows: [i32; ROWS] = std::array::from_fn(|i| i.min(n - 1) as i32);
        let scale = [(cap / 4) as f32 / w4 as f32];
        let b = &mut self.binding;
        let x = TensorRef::from_array_view(([n, 3, 48, width], tensor))?;
        b.bind_input("x", &x)?;
        if cap != SMALL {
            // The first convolution sees the exact original tensor. Only
            // intermediate features are gathered into a fixed workspace.
            // Suppress extra columns before every spatial convolution and
            // correct the denominator of all global averages.
            let valid = width.div_ceil(2);
            for (i, v) in columns[..cap / 2].iter_mut().enumerate() {
                *v = i.min(valid - 1) as i32;
            }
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
            b.bind_input(
                "widx",
                &*TensorRef::from_array_view(([cap / 2], &columns[..cap / 2]))?,
            )?;
            b.bind_input("nidx", &*TensorRef::from_array_view(([ROWS], &rows[..]))?)?;
        }
        let result = self.session.run_binding(b)?;
        let (shape, ids) = result[0].try_extract_tensor::<i32>()?;
        if shape.as_ref() != [ROWS as i64, (cap / 8) as i64] {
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

// The first *actual* batch for each model is answered by the CPU. Use its
// exact tensor and winning symbols to prepare and check the GPU off the
// critical path. A loader can return a session, never an OCR result.
struct FirstBatch {
    rows: usize,
    width: usize,
    classes: usize,
    input: Vec<f32>,
    expected: Vec<i32>,
}

impl FirstBatch {
    fn prepare(self, mut model: Bucket) -> Result<Bucket> {
        let actual = model.read(&self.input, self.rows, self.width, self.classes)?;
        if actual.values != self.expected {
            return Err("OCR token mismatch during GPU initialization".into());
        }
        Ok(model)
    }
}

struct Loader {
    first: [Option<SyncSender<FirstBatch>>; 3],
    receiver: Receiver<(usize, std::result::Result<Bucket, String>)>,
}

#[derive(Default)]
pub(super) struct Recognizer {
    loader: Option<Loader>,
    models: [Option<Bucket>; 3],
    #[cfg(test)]
    strict: bool,
    #[cfg(test)]
    runs: [usize; 3],
    #[cfg(test)]
    positions: usize,
    #[cfg(test)]
    verify: bool,
    #[cfg(test)]
    checked_positions: usize,
    #[cfg(test)]
    failed: [bool; 3],
}

impl Recognizer {
    pub(super) fn start(environment: Environment, assets: &Path) -> Self {
        // Build only after the equipment worker is requested. Compilation
        // overlaps the scalar path. Each session has one exclusive owner,
        // receives at most one real batch and is never run concurrently.
        let (ready, receiver) = mpsc::channel();
        let first = std::array::from_fn(|index| {
            let assets = assets.to_path_buf();
            let env = environment.clone();
            let ready = ready.clone();
            let (tx, rx) = mpsc::sync_channel::<FirstBatch>(1);
            let launched = std::thread::Builder::new()
                .name("ocr-gpu-load".into())
                .spawn(move || {
                    crate::background::lower_priority();
                    let result = Bucket::load(&env, &assets, CAPACITIES[index], None)
                        .and_then(|model| rx.recv()?.prepare(model))
                        .map_err(|e| e.to_string());
                    let _ = ready.send((index, result));
                });
            if launched.is_err() {
                telemetry::count("ocr_gpu_thread_failed");
                return None;
            }
            Some(tx)
        });
        Self {
            loader: Some(Loader { first, receiver }),
            ..Default::default()
        }
    }

    pub(super) fn begin_card(&mut self) {
        let Some(loader) = &mut self.loader else {
            return;
        };
        for (idx, loaded) in loader.receiver.try_iter() {
            loader.first[idx] = None;
            match loaded {
                Ok(model) => {
                    self.models[idx] = Some(model);
                    telemetry::count("ocr_gpu_ready");
                }
                Err(error) => {
                    #[cfg(test)]
                    {
                        self.failed[idx] = true;
                    }
                    telemetry::event(Level::Warn, "ocr_gpu_load_failed", error);
                }
            }
        }
    }

    pub(super) fn prepare(
        &mut self,
        tensor: &[f32],
        n: usize,
        width: usize,
        classes: usize,
        scores: &[f32],
    ) {
        let Some(loader) = self.loader.as_mut() else {
            return;
        };
        let Some(index) = bucket(n, width) else {
            return;
        };
        let Some(sender) = loader.first[index].take() else {
            return;
        };
        let expected = scores
            .chunks_exact(classes)
            .map(|row| super::winner(row) as i32)
            .collect();
        let first = FirstBatch {
            rows: n,
            width,
            classes,
            input: tensor.to_vec(),
            expected,
        };
        if sender.try_send(first).is_err() {
            telemetry::count("ocr_gpu_loader_stopped");
        }
    }

    pub(super) fn read(
        &mut self,
        tensor: &[f32],
        n: usize,
        width: usize,
        classes: usize,
    ) -> Result<Option<Tokens>> {
        let Some(idx) = bucket(n, width) else {
            telemetry::count("ocr_gpu_unhandled_width");
            return Ok(None);
        };
        let Some(model) = self.models[idx].as_mut() else {
            return Ok(None);
        };
        match model.read(tensor, n, width, classes) {
            Ok(tokens) => {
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
                *self = Self::default();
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
    ) -> Result<Self> {
        let mut result = Self {
            strict: true,
            verify: profile.is_some(),
            ..Default::default()
        };
        for (slot, cap) in result.models.iter_mut().zip(CAPACITIES) {
            *slot = Some(Bucket::load(env, assets, cap, profile)?);
        }
        Ok(result)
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
            for model in self.models.iter_mut().flatten() {
                model
                    .session
                    .end_profiling()
                    .expect("finish GPU recognizer profile");
            }
        }
        serde_json::json!({"batches":self.runs,"positions":self.positions,
            "checkedPositions":self.checked_positions,
            "failed":self.failed, "ready":self.models.each_ref().map(Option::is_some),
            "bytes":self.runs.iter().zip(CAPACITIES).map(|(n,c)|n*ROWS*(c/8)*4).sum::<usize>()})
    }
}
