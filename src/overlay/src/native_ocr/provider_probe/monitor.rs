//! Test-only residency sampling, kept separate from latency and ORT profiling.
//! Query the same high-performance adapter for the entire process, including
//! model creation and destruction. Samples can miss transient peaks.
use super::Result;
use serde_json::{json, Value};
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows::Win32::Graphics::Dxgi::*;

pub(super) struct Monitor {
    stop: mpsc::Sender<()>,
    task: thread::JoinHandle<std::result::Result<Value, String>>,
}

impl Monitor {
    pub(super) fn start() -> Result<Self> {
        let (ready, started) = mpsc::sync_channel(1);
        let (stop, rx) = mpsc::channel();
        let task = thread::Builder::new()
            .name("ocr-dxgi-sampler".into())
            .spawn(move || sample(ready, rx).map_err(|e| e.to_string()))?;
        if started.recv().is_err() {
            return Err(task
                .join()
                .map_err(|_| "DXGI sampler stopped")?
                .err()
                .unwrap_or_else(|| "no DXGI data".into())
                .into());
        }
        Ok(Self { stop, task })
    }

    pub(super) fn finish(self) -> Result<Value> {
        let _ = self.stop.send(());
        Ok(self.task.join().map_err(|_| "DXGI sampler stopped")??)
    }
}

fn sample(ready: mpsc::SyncSender<()>, stop: mpsc::Receiver<()>) -> Result<Value> {
    // SAFETY: owned COM references stay on this thread. Query writes a full
    // DXGI_QUERY_VIDEO_MEMORY_INFO for node zero of the selected adapter.
    let adapter: IDXGIAdapter3 = unsafe {
        let factory: IDXGIFactory6 = CreateDXGIFactory1()?;
        factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE)?
    };
    let desc = unsafe { adapter.GetDesc1()? };
    if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
        return Err("no hardware adapter".into());
    }
    let query = |segment| -> Result<u64> {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        unsafe {
            adapter.QueryVideoMemoryInfo(0, segment, &mut info)?;
        }
        Ok(info.CurrentUsage)
    };
    let mut values = Vec::with_capacity(4096);
    let start = Instant::now();
    loop {
        let end = !matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty));
        let local = query(DXGI_MEMORY_SEGMENT_GROUP_LOCAL)?;
        let other = query(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL)?;
        values.push([start.elapsed().as_micros() as u64, local, other]);
        if values.len() == 1 {
            ready.send(())?;
        }
        if end {
            break;
        }
        thread::sleep(Duration::from_micros(750));
    }
    Ok(json!({"vendor":desc.VendorId,"device":desc.DeviceId,
        "luid":[desc.AdapterLuid.HighPart,desc.AdapterLuid.LowPart],
        "columns":["elapsedUs","localBytes","nonLocalBytes"],"samples":values}))
}
