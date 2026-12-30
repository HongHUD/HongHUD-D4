//! One DirectML/D3D12 queue for the lifetime of one group of recognizers.
//! The DML2 bootstrap and all borrowed pointers stay on the loader thread.
//! DML1 holds its own strong references in every registered session.
use super::{local_runtime, Result};
use ort::{
    environment::Environment,
    ep::{
        directml::{self, DMLSessionBuilderExt, PerformancePreference},
        DirectML,
    },
    session::{builder::SessionBuilder, Session},
    AsPointer,
};

pub(super) struct Device {
    bootstrap: SessionBuilder,
}

impl Device {
    pub(super) fn new(env: &Environment) -> Result<Self> {
        local_runtime()?;
        let ep = DirectML::default()
            .with_performance_preference(PerformancePreference::HighPerformance)
            .build()
            .error_on_failure();
        let bootstrap = Session::builder(env)?
            .with_memory_pattern(false)?
            .with_parallel_execution(false)?
            .with_execution_providers([ep])?;
        Ok(Self { bootstrap })
    }

    pub(super) fn attach(&self, mut options: SessionBuilder) -> Result<SessionBuilder> {
        let api = directml::api().ok_or("DirectML API unavailable")?;
        let device = self
            .bootstrap
            .dml_device()
            .ok_or("missing DML device API")??;
        let queue = self
            .bootstrap
            .d3d_command_queue()
            .ok_or("missing D3D12 queue API")??;
        if device.is_null() || queue.is_null() {
            return Err("no DML device or queue".into());
        }
        // SAFETY: ORT 1.24.4 returns non-owning pointers to one DML factory's
        // members. Their owner is still alive, and options is exclusively held.
        // DML1 registers strong references. Do not release the borrowed pointers.
        unsafe {
            ort::Error::result_from_status((api.SessionOptionsAppendExecutionProvider_DML1)(
                options.ptr_mut(),
                device.cast(),
                queue.cast(),
            ))?;
        }
        if options.dml_device().ok_or("missing DML device API")?? != device
            || options.d3d_command_queue().ok_or("missing queue API")?? != queue
        {
            return Err("DML1 device/queue mismatch".into());
        }
        Ok(options)
    }
}
