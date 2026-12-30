//! Equipment replay only. No provider override or experimental DLL lookup in the app.
//! Construction, operator placement and memory observations are separate from timing.
use super::{OcrWorker, Result};
use ort::{
    ep::{directml::PerformancePreference, DirectML},
    session::{builder::SessionBuilder, Session},
};
use serde_json::{json, Value};
use std::{collections::HashSet, env, fs, path::PathBuf, time::Instant};
use windows::{core::Interface, Win32::Graphics::Dxgi::*};

mod monitor;

pub(super) struct Probe {
    monitor: Option<monitor::Monitor>,
    mode: String,
    directory: PathBuf,
    profile: bool,
    samples: Vec<Value>,
    started: Instant,
    startup_us: u128,
    fallback: Option<String>,
}

impl Probe {
    pub(super) fn open(equipment: bool) -> Result<Option<Self>> {
        if !equipment {
            return Ok(None);
        }
        let Some(dir) = env::var_os("D4_OCR_PROBE") else {
            return Ok(None);
        };
        let mode = env::var("D4_OCR_PROVIDER")?;
        if !matches!(
            mode.as_str(),
            "cpu"
                | "cpu-aligned"
                | "dml"
                | "dml-detector"
                | "dml-recognizer"
                | "prefer-dml"
                | "native"
                | "native-both"
                | "full-gpu"
                | "automatic"
                | "just-started"
                | "prepared"
        ) {
            return Err("unknown OCR probe provider".into());
        }
        let directory = PathBuf::from(dir);
        // An exclusive output per process prevents two workers from sharing a trace.
        fs::create_dir(&directory)?;
        let profile = env::var_os("D4_OCR_PROFILE").is_some();
        if mode == "prepared" && profile {
            return Err("prepared is timing only; use native for operator and token checks".into());
        }
        let samples = if profile { vec![memory()?] } else { Vec::new() };
        Ok(Some(Self {
            monitor: env::var_os("D4_OCR_WATCH")
                .map(|_| monitor::Monitor::start())
                .transpose()?,
            mode,
            directory,
            profile,
            samples,
            started: Instant::now(),
            startup_us: 0,
            fallback: None,
        }))
    }

    pub(super) fn accelerator(
        &self,
        env: &ort::environment::Environment,
        assets: &std::path::Path,
    ) -> Result<super::gpu::Pipeline> {
        if self.live() {
            let mut pipeline = super::gpu::Pipeline::deferred(env.clone(), assets);
            if self.mode != "automatic" {
                pipeline.prepare();
            }
            Ok(pipeline)
        } else if matches!(self.mode.as_str(), "native" | "native-both" | "full-gpu") {
            super::gpu::Pipeline::measured(
                env,
                assets,
                self.profile.then_some(self.directory.as_path()),
                self.mode == "full-gpu",
            )
        } else {
            Ok(Default::default())
        }
    }

    pub(super) fn live(&self) -> bool {
        matches!(
            self.mode.as_str(),
            "prepared" | "automatic" | "just-started"
        )
    }

    pub(super) fn configure(
        &self,
        mut options: SessionBuilder,
        model: &str,
        dml: bool,
    ) -> Result<SessionBuilder> {
        if self.profile {
            options = options.with_profiling(self.directory.join(model))?;
        }
        if dml || self.mode == "cpu-aligned" {
            options = options
                .with_memory_pattern(false)?
                .with_parallel_execution(false)?;
        }
        if dml {
            // Registration must fail loudly. Per-operator CPU fallback is counted
            // in ORT's trace, not conflated with a successful GPU dispatch.
            let provider = DirectML::default()
                .with_performance_preference(PerformancePreference::HighPerformance)
                .build()
                .error_on_failure();
            options = options.with_execution_providers([provider])?;
        }
        Ok(options)
    }

    pub(super) fn sessions(
        &mut self,
        create: impl Fn(&Self, bool, bool) -> Result<(Session, Session)>,
    ) -> Result<(Session, Session)> {
        let both = matches!(self.mode.as_str(), "dml" | "prefer-dml");
        let result = match create(
            self,
            both || self.mode == "dml-detector" || self.mode == "native-both",
            both || self.mode == "dml-recognizer",
        ) {
            Err(error) if self.mode == "prefer-dml" => {
                let reason = error.to_string();
                let pair = create(self, false, false)?;
                self.fallback = Some(reason);
                pair
            }
            result => result?,
        };
        self.startup_us = self.started.elapsed().as_micros();
        if self.profile {
            self.samples.push(memory()?);
        }
        Ok(result)
    }

    pub(super) fn await_ready(&mut self, gpu: &mut super::gpu::Pipeline) -> Result<()> {
        if self.mode == "prepared" {
            gpu.wait_for_preparation()?;
            self.startup_us = self.started.elapsed().as_micros();
        }
        Ok(())
    }

    pub(super) fn after_read(&mut self) {
        if self.profile {
            self.samples
                .push(memory().expect("read process DXGI usage"));
        }
    }
}

impl Drop for OcrWorker {
    fn drop(&mut self) {
        let Some(probe) = self.probe.take() else {
            return;
        };
        if std::thread::panicking() {
            return;
        }
        if probe.profile {
            self.detector.end_profiling().expect("flush detector trace");
            self.recognizer
                .end_profiling()
                .expect("flush recognizer trace");
        }
        let batches = self.gpu.finish(probe.profile);
        if let Some(monitor) = probe.monitor {
            self.release_gpu();
            let report = monitor.finish().expect("collect OCR residency samples");
            fs::write(probe.directory.join("residency.json"), report.to_string())
                .expect("save residency samples");
        }
        let data = json!({
            "gpu":batches,"mode":probe.mode, "profile":probe.profile, "fallback":probe.fallback,
            "startup_us":probe.startup_us, "dxgi":probe.samples, "api":ort::MINOR_VERSION,
        });
        fs::write(probe.directory.join("session.json"), data.to_string())
            .expect("save OCR probe summary");
    }
}

// DXGI CurrentUsage is process-local, not total board usage. Sampling after
// setup and each read observes residency, not the peak between samples.
fn memory() -> Result<Value> {
    let mut devices = Vec::new();
    let mut seen = HashSet::new();
    // SAFETY: each COM object owns its reference. QueryVideoMemoryInfo receives
    // an initialized, live result buffer for this call only.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for index in 0.. {
            let device = match factory.EnumAdapters1(index) {
                Ok(device) => device,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(e.into()),
            };
            let desc = device.GetDesc1()?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0
                || !seen.insert((desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart))
            {
                continue;
            }
            let Ok(adapter) = device.cast::<IDXGIAdapter3>() else {
                continue;
            };
            let query = |segment| {
                let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                adapter
                    .QueryVideoMemoryInfo(0, segment, &mut info)
                    .ok()
                    .map(|()| info.CurrentUsage)
            };
            devices.push(json!({
                "index": index, "vendor": desc.VendorId, "device": desc.DeviceId,
                "local": query(DXGI_MEMORY_SEGMENT_GROUP_LOCAL),
                "nonlocal": query(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL),
            }));
        }
    }
    Ok(Value::Array(devices))
}
