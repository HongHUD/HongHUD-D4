//! Compare submission order on one verified, resident source at a time.
//! Repetitions never feed a scene tracker or stand in for a capture sequence.
use super::*;
mod demand;
use crate::capture::{has_visual_detail, readback, whispers, CaptureStatus};
use std::{env, fs, io::Write, path::Path};

#[derive(serde::Deserialize)]
struct Clients {
    inputs: Vec<Client>,
}

#[derive(serde::Deserialize)]
struct Client {
    id: String,
    client: [usize; 4],
}

struct Clocks {
    period: ID3D11Query,
    stamps: [ID3D11Query; 4],
}

impl Clocks {
    fn new(gpu: &Hardware) -> Self {
        Self {
            period: gpu.query(D3D11_QUERY_TIMESTAMP_DISJOINT),
            stamps: std::array::from_fn(|_| gpu.query(D3D11_QUERY_TIMESTAMP)),
        }
    }

    // Read queries only after the timed host path, never between dispatches.
    // Keep invalid timestamp samples in the output with null GPU durations.
    fn read(&self, gpu: &Hardware, first: bool) -> Option<serde_json::Value> {
        let f: D3D11_QUERY_DATA_TIMESTAMP_DISJOINT = unsafe { gpu.result(&self.period) };
        let t: [u64; 4] = self.stamps.each_ref().map(|q| unsafe { gpu.result(q) });
        if f.Disjoint.as_bool() || f.Frequency == 0 || !t.is_sorted() {
            return None;
        }
        let ns = |ticks: u64| ticks as f64 * 1e9 / f.Frequency as f64;
        let spans = [t[1] - t[0], t[2] - t[1], t[3] - t[2]];
        let [vision, whispers, copy] = if first {
            [spans[1], spans[2], spans[0]]
        } else {
            spans
        };
        Some(serde_json::json!({
            "vision":ns(vision), "whispers":ns(whispers), "bgra":ns(copy),
            "total":ns(t[3] - t[0])
        }))
    }
}

// Changing the D3D11 bind flags exercises both paths of Detector::dispatch
// without changing a single source byte. One source and staging texture are
// retained across both orders. Source upload and allocation are outside timing.
struct Surface {
    src: ID3D11Texture2D,
    staging: ID3D11Texture2D,
    original: (usize, usize),
    origin: (usize, usize),
    size: (usize, usize),
    out: Vec<u8>,
}

impl Surface {
    fn new(
        gpu: &Hardware,
        pixels: &[u8],
        original: (usize, usize),
        [x, y, w, h]: [usize; 4],
        direct: bool,
    ) -> Self {
        let format = DXGI_FORMAT_B8G8R8A8_UNORM;
        let bind = if direct {
            D3D11_BIND_SHADER_RESOURCE
        } else {
            D3D11_BIND_RENDER_TARGET
        };
        let src = whispers::texture(
            &gpu.dev,
            original.0 as _,
            original.1 as _,
            format,
            bind,
            Some(pixels),
        )
        .unwrap();
        let staging =
            whispers::texture(&gpu.dev, w as _, h as _, format, D3D11_BIND_FLAG(0), None).unwrap();
        Self {
            src,
            staging,
            original,
            origin: (x, y),
            size: (w, h),
            out: Vec::with_capacity(w * h * 4),
        }
    }

    fn copy(&self, ctx: &ID3D11DeviceContext) {
        // load_original validates recorded client bounds against the untouched image.
        unsafe {
            readback::copy_client(
                ctx,
                &self.src,
                &self.staging,
                self.original,
                self.origin,
                self.size,
            );
        }
    }

    fn matches(&self, original: &[u8], client: &[u8]) -> bool {
        let (x, y) = self.origin;
        let (w, h) = self.size;
        client.len() == 4 * w * h
            && client.chunks_exact(4 * w).enumerate().all(|(i, row)| {
                let at = ((y + i) * self.original.0 + x) * 4;
                row == &original[at..at + 4 * w]
            })
    }
}

fn measure(
    gpu: &mut Hardware,
    world: &mut whispers::Detector,
    frame: &mut Surface,
    clocks: Option<&Clocks>,
    first: bool,
) -> (Evidence, serde_json::Value) {
    measure_view(gpu, world, frame, clocks, first, true)
}

fn measure_view(
    gpu: &mut Hardware,
    world: &mut whispers::Detector,
    frame: &mut Surface,
    clocks: Option<&Clocks>,
    first: bool,
    shared: bool,
) -> (Evidence, serde_json::Value) {
    let ctx = &gpu.ctx;
    let mark = |i: usize| {
        if let Some(q) = clocks {
            unsafe { ctx.End(&q.stamps[i]) };
        }
    };
    let mut transfer = readback::Transfer::default();
    let start = Instant::now();
    if let Some(q) = clocks {
        unsafe { ctx.Begin(&q.period) };
    }
    mark(0);
    if first {
        frame.copy(ctx);
        mark(1);
    }
    let view = gpu
        .detector
        .dispatch_client(&gpu.dev, ctx, &frame.src, frame.origin, frame.size)
        .unwrap().expect("eligible client");
    mark(1 + usize::from(first));
    if shared {
        assert!(world.dispatch_shared(ctx, view));
    } else {
        drop(view);
        assert!(world.dispatch(&gpu.dev, ctx, &frame.src, frame.origin, frame.size).unwrap());
    }
    mark(2 + usize::from(first));
    if !first {
        frame.copy(ctx);
        mark(3);
    }
    if let Some(q) = clocks {
        unsafe { ctx.End(&q.period) };
    }
    let submitted = Instant::now();
    let status = unsafe {
        readback::receive_timed(
            ctx,
            &frame.staging,
            frame.size,
            &mut frame.out,
            None,
            Some(&mut transfer),
        )
    };
    assert_eq!(status, CaptureStatus::NewFrame);
    let copied = Instant::now();
    let map = world.bounds(ctx, frame.size).unwrap();
    let world_read = Instant::now();
    assert!(
        has_visual_detail(&frame.out),
        "uniform frame cannot verify stable detection"
    );
    let checked = Instant::now();
    // Detector::read includes the optional slot result and CPU decoding.
    let mut found = gpu.detector.read(ctx).unwrap();
    let vision_read = Instant::now();
    found.refine(&frame.out, frame.size);
    found.set_whispers(map);
    let end = Instant::now();

    assert!(!transfer.grew);
    assert_eq!(transfer.payload, frame.out.len());
    let gpu_ns = clocks.and_then(|q| q.read(gpu, first));
    let host = serde_json::json!({
        "submit_ns": (submitted-start).as_nanos(), "map_ns": transfer.map_ns,
        "copy_ns": transfer.copy_ns.unwrap(), "whispers_read_ns": (world_read-copied).as_nanos(),
        "detail_ns": (checked-world_read).as_nanos(), "vision_read_ns": (vision_read-checked).as_nanos(),
        "refine_ns": (end-vision_read).as_nanos(), "total_ns": (end-start).as_nanos(),
        "bytes": transfer.payload, "row_pitch": transfer.pitch, "gpu_ns":gpu_ns,
    });
    (found, host)
}

fn enabled(name: &str) -> bool {
    match env::var_os(name).as_deref() {
        None => false,
        Some(v) if v == "1" => true,
        Some(v) if v == "0" => false,
        _ => panic!("{name} must be 1 or 0"),
    }
}

#[test]
#[ignore = "requires D3D11 and verified D4_VISION_REPLAY, D4_PIPELINE_CLIENTS, D4_PIPELINE_RESULTS"]
fn same_frame_copy_order() {
    let cases = inputs();
    let clients: Clients =
        serde_json::from_slice(&fs::read(env::var_os("D4_PIPELINE_CLIENTS").unwrap()).unwrap())
            .unwrap();
    assert!(!cases.is_empty() && cases.len() == clients.inputs.len());
    let timestamps = enabled("D4_PIPELINE_GPU_TIMING");
    let control = enabled("D4_PIPELINE_CONTROL");
    let out = fs::File::create_new(env::var_os("D4_PIPELINE_RESULTS").unwrap()).unwrap();
    let mut log = std::io::BufWriter::new(out);
    let mut ids = std::collections::HashSet::new();
    for ((id, path, expected_map), client) in cases.into_iter().zip(clients.inputs) {
        assert_eq!(id, client.id);
        assert!(!id.is_empty() && ids.insert(id.clone()));
        let (pixels, original) = load_original(Path::new(&path), client.client);
        let mut gpu = Hardware::new();
        let mut world = whispers::Detector::new(&gpu.dev).unwrap();
        let clocks = timestamps.then(|| Clocks::new(&gpu));
        let mut reference = None;
        let mut slot_reference = None;
        for direct in [true, false] {
            let mut frame = Surface::new(&gpu, &pixels, original, client.client, direct);
            for slot in [false, true] {
                // The on/off comparison measures cost, not the frequency of a live request.
                gpu.detector.request_slot = slot;
                // 20 warmups and 200 timed observations per arm, ABBA then BAAB.
                // Control uses the original order in both arms to measure noise.
                for i in 0..440 {
                    let arm_b = matches!(i % 8, 1 | 2 | 4 | 7);
                    let first = arm_b && !control;
                    let (found, mut sample) =
                        measure(&mut gpu, &mut world, &mut frame, clocks.as_ref(), first);
                    assert!(
                        frame.matches(&pixels, &frame.out),
                        "{id} changed client bytes"
                    );
                    assert_eq!(found.world_map, expected_map, "{id} map");
                    assert_eq!(found, *reference.get_or_insert(found), "{id} evidence");
                    if slot {
                        assert!(
                            gpu.detector.slot_probe.is_some(),
                            "{id} slot initialization failed"
                        );
                        let result = gpu.detector.slot;
                        assert_eq!(result, *slot_reference.get_or_insert(result), "{id} slot");
                    } else {
                        assert_eq!(gpu.detector.slot, SlotObservation::Uncertain);
                    }
                    if i < 40 {
                        continue;
                    }
                    sample["id"] = serde_json::json!(id);
                    sample["index"] = serde_json::json!(i - 40);
                    sample["arm"] = (if arm_b { "B" } else { "A" }).into();
                    sample["copy_first"] = first.into();
                    sample["control"] = control.into();
                    sample["srv"] = direct.into();
                    sample["slot"] = slot.into();
                    sample["gpu_timing"] = timestamps.into();
                    writeln!(log, "{sample}").unwrap();
                }
                log.flush().unwrap();
                eprintln!(
                    "{id} srv={direct} slot={slot} control={control} gpu={timestamps}: 200 pairs"
                );
            }
        }
    }
    crate::telemetry::flush();
}

// Hold one completed snapshot while reading the source again. These are
// independent memory operations on one original, never votes or input events.
#[test]
#[ignore = "requires D3D11, D4_VISION_REPLAY, D4_PIPELINE_CLIENTS and D4_SNAPSHOT_RESULTS"]
fn share_client_snapshot() {
    use crate::capture::{ClientBuffer, FrameSource};
    use std::sync::Arc;
    let cases = inputs();
    let clients: Clients =
        serde_json::from_slice(&fs::read(env::var_os("D4_PIPELINE_CLIENTS").unwrap()).unwrap())
            .unwrap();
    assert!(!cases.is_empty() && cases.len() == clients.inputs.len());
    let out = fs::File::create_new(env::var_os("D4_SNAPSHOT_RESULTS").unwrap()).unwrap();
    let mut log = std::io::BufWriter::new(out);
    let mut ids = std::collections::HashSet::new();
    let gpu = Hardware::new();
    let ctx = &gpu.ctx;
    for ((id, path, _), client) in cases.into_iter().zip(clients.inputs) {
        assert_eq!(id, client.id);
        assert!(!id.is_empty() && ids.insert(id.clone()));
        let (pixels, original) = load_original(Path::new(&path), client.client);
        let mut frame = Surface::new(&gpu, &pixels, original, client.client, true);
        let mut shared = ClientBuffer::default();
        let mut last = [None, None];
        let (w, h) = frame.size;
        // Each arm has its own reader and writer, including during warmup.
        for i in 0..240 {
            let share = matches!(i % 8, 1 | 2 | 4 | 7);
            let start = Instant::now();
            frame.copy(ctx);
            let receive =
                |out: &mut Vec<u8>| unsafe { readback::receive(ctx, &frame.staging, (w, h), out) };
            let status = if share {
                shared.capture(receive)
            } else {
                receive(&mut frame.out)
            };
            assert_eq!(status, CaptureStatus::NewFrame);
            let handoff = Instant::now();
            let retained = if share {
                shared.view(w, h).snapshot("snapshot_bench_shared")
            } else {
                Arc::new(frame.out.clone())
            };
            let end = Instant::now();
            let storage = if share {
                shared.as_ptr()
            } else {
                frame.out.as_ptr()
            };
            assert_eq!(retained.as_ptr() == storage, share);
            assert!(frame.matches(&pixels, &retained));
            if let Some(old) = last[usize::from(share)].replace(retained) {
                assert_ne!(old.as_ptr(), storage);
                assert!(frame.matches(&pixels, &old));
            }
            if i >= 40 {
                writeln!(
                    log,
                    "{}",
                    serde_json::json!({
                        "id":id,"share":share,"index":i-40,"bytes":4*w*h,
                        "handoff_ns":(end-handoff).as_nanos(),"total_ns":(end-start).as_nanos()
                    })
                )
                .unwrap();
            }
        }
        log.flush().unwrap();
    }
    crate::telemetry::flush();
}
