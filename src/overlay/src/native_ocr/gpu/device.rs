//! One provider factory per allocation policy. Cloned recognition sessions
//! use the same D3D12 queue. The detector does not retain its scratch arena.
//! All registration and graph construction stays on the loader thread.
use super::{local_runtime, OcrThreads, Result};
use ort::{
    environment::Environment,
    ep::directml::DMLSessionBuilderExt,
    session::{builder::SessionBuilder, Session},
    AsPointer,
};

pub(super) struct Device {
    seed: SessionBuilder,
}

fn handles(builder: &SessionBuilder) -> Result<(*mut (), *mut ())> {
    let dml = builder.dml_device().ok_or("DML API unavailable")??;
    let queue = builder.d3d_command_queue().ok_or("DML API unavailable")??;
    if dml.is_null() || queue.is_null() {
        return Err("no DML device or queue".into());
    }
    Ok((dml, queue))
}

impl Device {
    pub(super) fn new(env: &Environment, pool: bool) -> Result<Self> {
        local_runtime()?;
        let mut seed = Session::builder(env)?
            .with_intra_threads(1)?
            .with_inter_threads(1)?
            .with_memory_pattern(false)?
            .with_parallel_execution(false)?
            .with_config_entry("session.disable_cpu_ep_fallback", "1")?;
        if !pool {
            seed = seed.with_config_entry("ep.dml.disable_memory_arena", "1")?;
        }
        // The generic DML registration accepts disable_metacommands. The
        // direct DML1 registration in the pinned runtime cannot set it.
        let keys = [
            c"performance_preference".as_ptr(),
            c"device_filter".as_ptr(),
            c"disable_metacommands".as_ptr(),
        ];
        let values = [
            c"high_performance".as_ptr(),
            c"gpu".as_ptr(),
            c"true".as_ptr(),
        ];
        // SAFETY: the key/value arrays have identical length, their C strings
        // are static and ORT is called with exclusively held session options.
        unsafe {
            ort::Error::result_from_status((ort::api().SessionOptionsAppendExecutionProvider)(
                seed.ptr_mut(),
                c"DML".as_ptr(),
                keys.as_ptr(),
                values.as_ptr(),
                keys.len(),
            ))?;
        }
        handles(&seed)?;
        Ok(Self { seed })
    }

    pub(super) fn options(&self, profile: Option<std::path::PathBuf>) -> Result<SessionBuilder> {
        let seed = &self.seed;
        let expected = handles(seed)?;
        // ORT 1.24.4 copies shared_ptrs to execution provider factories in
        // CloneSessionOptions. Fail closed if a future runtime changes that.
        let options = (*seed).clone();
        if handles(&options)? != expected {
            return Err("different DML device or queue after cloning".into());
        }
        let mut options = options.with_thread_manager(OcrThreads)?;
        if let Some(path) = profile {
            options = options.with_profiling(path)?;
        }
        Ok(options)
    }
}
