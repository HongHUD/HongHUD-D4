use crate::affix::{OcrLine, OcrResponse};
use crate::matcher::RectI;
use crate::telemetry::{self, Level};
use ort::{environment::{Environment, ThreadManager}, session::Session, value::TensorRef};
use std::{error::Error, path::Path, sync::Mutex};
use unicode_normalization::UnicodeNormalization;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const EQUIPMENT_DETECTOR_HEIGHT: usize = 1280;

#[cfg(all(test, feature = "ocr-directml"))]
mod provider_probe;
#[cfg(any(test, feature = "ocr-gpu"))]
mod buckets;
#[cfg(any(test, all(feature = "ocr-gpu", not(feature = "ocr-compute"))))]
mod detector_layout;
#[cfg(any(test, all(feature = "ocr-gpu", not(feature = "ocr-compute"))))]
mod phases;
#[cfg(feature = "ocr-gpu")]
mod gpu;
#[cfg(feature = "ocr-compute")]
mod compute;
mod regions;
mod rows;
use rows::Batch;

enum Recognition<'a> {
    Scores(ort::session::SessionOutputs<'a>),
    #[cfg(all(feature = "ocr-gpu", not(feature = "ocr-compute")))]
    Tokens(gpu::Tokens),
}

fn cpu_recognition<'a>(
    session: &'a mut Session, shape: [usize; 4], tensor: &[f32],
) -> ort::Result<Recognition<'a>> {
    let input = TensorRef::from_array_view((shape, tensor))?;
    session.run(ort::inputs![input]).map(Recognition::Scores)
}

fn winner(row: &[f32]) -> usize {
    // A clear blank majority cannot be beaten by another symbol.
    if row[0] > 0.55 {
        0
    } else if std::is_x86_feature_detected!("avx2") {
        unsafe { argmax_avx2(row) }
    } else {
        argmax_sse2(row)
    }
}

fn decode_line(
    rect: &RectI,
    alphabet: &[String],
    symbols: impl Iterator<Item = usize>,
    lines: &mut Vec<OcrLine>,
) {
    let mut text = String::new();
    let mut prev = 0;
    for best in symbols {
        if best != 0 && best != prev {
            text.push_str(&alphabet[best]);
        }
        prev = best;
    }
    if !text.trim().is_empty() {
        lines.push(OcrLine {
            text: text.nfkc().collect(),
            x: rect.x, y: rect.y, w: rect.w, h: rect.h,
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Detection {
    First,
    FullFallback,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowPass {
    Text,
    LossSign,
    Multiplier,
}

#[derive(Default, serde::Serialize)]
struct ModelTiming {
    detector_runs: usize,
    fallback_detection_us: u64,
    fallback_batches: usize,
    fallback_recognition_us: u64,
    loss_sign_batches: usize,
    loss_sign_us: u64,
    multiplier_batches: usize,
    multiplier_us: u64,
    detection_us: u64,
    recognition_us: u64,
    sampling_us: u64,
    decoding_us: u64,
    batches: Vec<(usize, usize)>,
}

impl ModelTiming {
    // Only count dispatched model calls. A dispatch can be cancelled
    // before detection, or resolve from verified text without any inference.
    fn record_batch(&mut self, pass: RowPass, rows: usize, stride: usize, us: u64) {
        self.batches.push((rows, stride));
        self.complete_groups(pass, 1, us);
    }

    fn complete_groups(&mut self, pass: RowPass, groups: usize, us: u64) {
        self.recognition_us += us;
        // Subsets of recognition_us, not additional elapsed time.
        let (count, time) = match pass {
            RowPass::Text if self.detector_runs > 1 => (&mut self.fallback_batches, &mut self.fallback_recognition_us),
            RowPass::Text => return,
            RowPass::LossSign => (&mut self.loss_sign_batches, &mut self.loss_sign_us),
            RowPass::Multiplier => (&mut self.multiplier_batches, &mut self.multiplier_us),
        };
        *count += groups;
        *time += us;
    }
}

pub(crate) struct OcrWorker {
    detector: Session,
    recognizer: Session,
    #[cfg(feature = "ocr-gpu")]
    gpu: gpu::Pipeline,
    alphabet: Vec<String>,
    tensor: Vec<f32>,
    sample_x: Vec<SampleBlock>,
    regions: regions::Regions,
    #[cfg(feature = "ocr-compute")]
    gpu_tokens: Vec<i32>,
    mask: Vec<u8>,
    components: Vec<(usize, usize)>,
    boxes: Vec<RectI>,
    lower_boxes: Vec<RectI>,
    timing: Option<ModelTiming>,
    #[cfg(all(test, feature = "ocr-directml"))]
    probe: Option<provider_probe::Probe>,
    #[cfg(test)]
    pub(crate) batch_completed: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

struct OcrThreads;

impl ThreadManager for OcrThreads {
    type Thread = std::thread::JoinHandle<()>;

    fn create(&self, work: impl FnOnce() + Send + 'static) -> ort::Result<Self::Thread> {
        std::thread::Builder::new().name("ocr-inference".into()).spawn(move || {
            crate::telemetry::count(if crate::background::lower_priority() {
                "ocr_inference_below_normal"
            } else {
                "ocr_inference_priority_error"
            });
            work();
        }).map_err(|err| ort::Error::new(err.to_string()))
    }

    fn join(thread: Self::Thread) -> ort::Result<()> {
        thread.join().map_err(|_| ort::Error::new("OCR inference thread panicked"))
    }
}

fn inference_threads(cores: usize, equipment: bool) -> usize {
    // The single equipment worker can use up to a third of a large host.
    // Keep the smaller paragon pool and low-core budgets unchanged.
    if equipment && cores >= 24 { 8 } else { (cores / 4).clamp(1, 4) }
}

// The default CPU package keeps serial session creation. In the optional
// build, prepare the two fallback sessions independently on a cold card.
fn open_models(
    environment: &Environment,
    assets: &Path,
    threads: usize,
    parallel: bool,
    configure: impl Fn(ort::session::builder::SessionBuilder, bool) -> Result<ort::session::builder::SessionBuilder>
        + Sync,
) -> Result<(Session, Session)> {
    let open = |detector: bool| -> Result<Session> {
        let spin_us = if threads > 4 { "150" } else { "100" };
        let base = Session::builder(environment)?
            .with_intra_threads(threads)?
            .with_thread_manager(OcrThreads)?
            .with_inter_threads(1)?
            .with_intra_op_spinning(true)?
            .with_config_entry("session.intra_op.spin_duration_us", spin_us)?
            .with_config_entry("session.intra_op.spin_backoff_max", "8")?
            .with_inter_op_spinning(false)?;
        let mut options = configure(base, detector)?;
        let name = if detector {
            // Reuse individual CPU activations instead of allocating a
            // second contiguous arena for repeated tooltip shapes.
            options = options.with_memory_pattern(false)?;
            "tiny_det.onnx"
        } else {
            "tiny_rec.onnx"
        };
        Ok(options.commit_from_file(assets.join(name))?)
    };
    if !parallel {
        return Ok((open(true)?, open(false)?));
    }
    std::thread::scope(|scope| {
        let job = std::thread::Builder::new()
            .name("ocr-cpu-load".into())
            .spawn_scoped(scope, || {
                crate::background::lower_priority();
                open(true).map_err(|e| e.to_string())
            });
        let recognizer = open(false);
        let detector = match job {
            Ok(job) => job.join().map_err(|_| "detector initialization stopped")??,
            Err(_) => open(true)?,
        };
        Ok((detector, recognizer?))
    })
}

impl OcrWorker {
    pub(crate) fn start(assets: &Path) -> Result<Self> {
        Self::start_for(assets, true, false)
    }

    #[cfg(feature = "ocr-gpu")]
    pub(super) fn start_preparing(assets: &Path) -> Result<Self> {
        Self::start_for(assets, true, true)
    }

    #[cfg(feature = "ocr-gpu")]
    pub(super) fn prepare_gpu(&mut self) {
        self.gpu.prepare();
    }

    #[cfg(feature = "ocr-gpu")]
    pub(super) fn release_gpu(&mut self) {
        self.gpu.release();
    }

    pub(crate) fn start_paragon(assets: &Path) -> Result<Self> {
        Self::start_for(assets, false, false)
    }

    fn start_for(assets: &Path, equipment: bool, prepare: bool) -> Result<Self> {
        Self::load(assets, equipment, prepare).inspect_err(|error| {
            telemetry::event(Level::Error, "ocr_model_load_failed", error);
        })
    }

    fn load(assets: &Path, equipment: bool, _prepare: bool) -> Result<Self> {
        #[cfg(all(test, feature = "ocr-directml"))]
        let mut probe = provider_probe::Probe::open(equipment)?;
        // Equipment and paragon OCR run on different threads; ORT allows
        // only one environment per process. Each worker keeps its own sessions.
        static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);
        let environment = {
            let mut shared = ENVIRONMENT.lock().map_err(|_| "OCR environment lock poisoned")?;
            if let Some(env) = shared.as_ref() {
                env.clone()
            } else {
                let dll = std::env::current_exe()?.with_file_name("onnxruntime.dll");
                let env = ort::init_from(dll)?.build()?;
                *shared = Some(env.clone());
                env
            }
        };
        #[cfg(feature = "ocr-gpu")]
        let gpu = if equipment {
            #[cfg(all(test, feature = "ocr-directml"))]
            if let Some(probe) = probe.as_ref() {
                probe.accelerator(&environment, assets)?
            } else {
                gpu::Pipeline::default()
            }
            #[cfg(not(all(test, feature = "ocr-directml")))]
            {
                let mut pipeline = gpu::Pipeline::deferred(environment.clone(), assets);
                if _prepare {
                    pipeline.prepare();
                }
                pipeline
            }
        } else {
            gpu::Pipeline::default()
        };
        let threads = inference_threads(
            std::thread::available_parallelism().map_or(1, usize::from),
            equipment,
        );
        let dictionary = std::fs::read_to_string(assets.join("tiny_dict.txt"))?;
        let regular = || {
            open_models(
                &environment,
                assets,
                threads,
                cfg!(feature = "ocr-gpu") && equipment,
                |opts, _| Ok(opts),
            )
        };
        #[cfg(all(test, feature = "ocr-directml"))]
        let (detector, recognizer) = match &mut probe {
            Some(p) => p.sessions(|p, det_gpu, rec_gpu| {
                open_models(&environment, assets, threads, p.live(), |opts, det| {
                    if det {
                        p.configure(opts, "det", det_gpu)
                    } else {
                        p.configure(opts, "rec", rec_gpu)
                    }
                })
            })?,
            None => regular()?,
        };
        #[cfg(not(all(test, feature = "ocr-directml")))]
        let (detector, recognizer) = regular()?;
        #[cfg(all(test, feature = "ocr-directml"))]
        let gpu = {
            let mut gpu = gpu;
            if let Some(p) = &mut probe {
                p.await_ready(&mut gpu)?;
            }
            gpu
        };
        Ok(Self {
            detector,
            recognizer,
            #[cfg(feature = "ocr-gpu")]
            gpu,
            #[cfg(all(test, feature = "ocr-directml"))]
            probe,
            alphabet: std::iter::once(String::new())
                .chain(dictionary.lines().map(str::to_owned))
                .chain(std::iter::once(" ".into()))
                .collect(),
            tensor: Vec::new(),
            sample_x: Vec::new(),
            regions: Default::default(),
            #[cfg(feature = "ocr-compute")]
            gpu_tokens: Vec::new(),
            mask: Vec::new(),
            components: Vec::new(),
            boxes: Vec::new(),
            lower_boxes: Vec::new(),
            timing: None,
            #[cfg(test)]
            batch_completed: None,
        })
    }

    pub(crate) fn read_crop(
        &mut self,
        crop: RectI,
        screen_height: usize,
        pixels: &[u8],
        equipment: bool,
    ) -> Result<Option<OcrResponse>> {
        self.read_crop_with_trace(crop, screen_height, pixels, equipment, false)
    }

    pub(crate) fn read_crop_with_trace(
        &mut self,
        crop: RectI,
        screen_height: usize,
        pixels: &[u8],
        equipment: bool,
        trace: bool,
    ) -> Result<Option<OcrResponse>> {
        self.read_cancellable(crop, screen_height, pixels, equipment, trace, &|| false)
    }

    // The generation test stays true once a request is superseded.
    // Never interrupt a model call in progress or tear down a warm session.
    pub(crate) fn read_cancellable(
        &mut self,
        crop: RectI,
        screen_height: usize,
        pixels: &[u8],
        equipment: bool,
        trace: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<OcrResponse>> {
        self.timing = trace.then(ModelTiming::default);
        #[cfg(feature = "ocr-gpu")]
        if equipment {
            if cancelled() { return Ok(None); }
            self.gpu.begin_card();
        }
        let result = self.infer_crop(crop, screen_height, pixels, equipment, trace, cancelled);
        // No preceding HUD or inventory Prepare: let the first scalar read
        // finish before GPU compilation competes with its CPU inference.
        #[cfg(feature = "ocr-gpu")]
        if equipment && matches!(result, Ok(Some(_))) && !cancelled() {
            self.gpu.completed_card();
        }
        #[cfg(all(test, feature = "ocr-directml"))]
        if let Some(probe) = &mut self.probe { probe.after_read(); }
        result.inspect_err(|error| {
            let source = if equipment { "Equipment" } else { "Paragon" };
            telemetry::event(Level::Error, "ocr_inference_failed", format_args!("{source} OCR: {error}"));
        })
    }

    // A failed or superseded read has no OcrResponse. Preserve the cost of
    // the finished model calls without returning any of its partial text.
    pub(crate) fn take_partial_timing(&mut self) -> Option<serde_json::Value> {
        self.timing.take().map(|model| serde_json::json!({
            "full_fallback":model.detector_runs > 1, "model":model,
        }))
    }

    fn infer_crop(
        &mut self,
        crop: RectI,
        screen_height: usize,
        pixels: &[u8],
        equipment: bool,
        trace: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<OcrResponse>> {
        let (w, h) = (usize::try_from(crop.w)?, usize::try_from(crop.h)?);
        if w == 0 || h == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(pixels.len())
        {
            return Err("invalid OCR crop".into());
        }
        #[cfg(feature = "ocr-compute")]
        if equipment {
            if cancelled() {return Ok(None);}
            self.gpu.upload(pixels,(w,h))?;
        }
        let whole = RectI { x: 0, y: 0, w: crop.w, h: crop.h };
        let region = if equipment { equipment_detector_crop(pixels, w, whole, screen_height) } else { whole };
        let source_height = if equipment {
            screen_height.max(EQUIPMENT_DETECTOR_HEIGHT)
        } else {
            EQUIPMENT_DETECTOR_HEIGHT
        };
        let (dw, dh) = detector_size(region, source_height);
        let (full_w, full_h) = detector_size(whole, EQUIPMENT_DETECTOR_HEIGHT);
        // Use the original pass when the smaller tensor would save less than 10%.
        let reduced = dw * dh * 10 <= full_w * full_h * 9;
        let (region, dw, dh) = if reduced { (region, dw, dh) } else { (whole, full_w, full_h) };
        let started = trace.then(std::time::Instant::now);
        let pass = if equipment { Detection::First } else { Detection::Other };
        if !self.detect(pixels, w, region, (dw, dh), pass, cancelled)? { return Ok(None); }
        let detected = started.map(|_| std::time::Instant::now());
        let mut lines = self.recognize_detected(pixels, w, h, screen_height, equipment, cancelled)?;
        // An obsolete partial read must not trigger a full-card fallback.
        if cancelled() { return Ok(None); }
        let fallback = reduced && !has_footer(&lines, screen_height, None);
        if fallback {
            if !self.detect(pixels, w, whole, (full_w, full_h), Detection::FullFallback, cancelled)? {
                return Ok(None);
            }
            lines = self.recognize_detected(pixels, w, h, screen_height, equipment, cancelled)?;
        }
        if equipment && !cancelled() {
            self.retry_loss_signs(pixels, w, &mut lines, cancelled)?;
            self.retry_multiplier(pixels, w, &mut lines, cancelled)?;
        }
        if cancelled() { return Ok(None); }
        let timing = started.zip(detected).map(|(started, detected)| serde_json::json!({
            "detector_crop": [region.x, region.y, region.w, region.h],
            "detector_input": [dw, dh],
            "full_input": [full_w, full_h],
            "first_detector_ms": (detected - started).as_secs_f64() * 1000.0,
            "full_fallback": fallback,
            "model": self.timing.take(),
        }));
        Ok(Some(OcrResponse { lines, timing }))
    }

    fn detect(
        &mut self,
        pixels: &[u8],
        pitch: usize,
        region: RectI,
        (dw, dh): (usize, usize),
        pass: Detection,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool> {
        let equipment = pass != Detection::Other;
        let det = crate::telemetry::span(if equipment { "ocr_det" } else { "paragon_ocr_det" });
        let len = 3 * dw * dh;
        #[cfg(all(feature = "ocr-gpu", not(feature = "ocr-compute")))]
        let capacity = equipment.then(|| self.gpu.detector_capacity(dw, dh)).flatten();
        #[cfg(feature = "ocr-compute")]
        let capacity = (equipment && self.gpu.can_detect((dw,dh))).then_some(len);
        #[cfg(not(feature = "ocr-gpu"))]
        let capacity: Option<usize> = None;
        #[cfg(feature = "ocr-compute")]
        let host = capacity.is_none() || self.gpu.verifying();
        #[cfg(not(feature = "ocr-compute"))]
        let host = true;
        let sample_host = |tensor:&mut Vec<f32>, xs:&mut Vec<_>| {
            tensor.resize(tensor.len().max(capacity.unwrap_or(len)),0.);
            sample(pixels, pitch, region, dw, dh, dw, &mut tensor[..len], xs, &DETECTOR_NORMALIZATION);
        };
        if host {sample_host(&mut self.tensor,&mut self.sample_x);}
        if cancelled() {return Ok(false);}
        if pass == Detection::FullFallback {
            telemetry::count("ocr_detector_full_fallback");
        }
        let mut infer = Some(crate::telemetry::span(if equipment {
            "ocr_det_model"
        } else {
            "paragon_ocr_det_model"
        }));
        let start = self.timing.as_ref().map(|_| std::time::Instant::now());
        let mut complete = |finished: Option<std::time::Instant>| {
            drop(infer.take());
            if let (Some(t), Some(start)) = (&mut self.timing, start) {
                let us = finished.unwrap_or_else(std::time::Instant::now).duration_since(start).as_micros() as u64;
                t.detection_us += us;
                if pass == Detection::FullFallback {
                    t.fallback_detection_us += us;
                }
                t.detector_runs += 1;
            }
        };
        let (ow, oh) = (region.w as usize, region.h as usize);
        #[cfg(feature = "ocr-gpu")]
        let accelerated = if let Some(_capacity) = capacity {
            self.gpu.detect(
                #[cfg(not(feature = "ocr-compute"))]
                &self.tensor[.._capacity],
                #[cfg(feature = "ocr-compute")]
                region,
                #[cfg(feature = "ocr-compute")]
                host.then(|| &self.tensor[..len]),
                (dw, dh), |map, stride, _verify| {
                    // A malformed result must not register as a successful
                    // detection and then count its CPU retry a second time.
                    if stride < dw || map.len() != stride * dh {
                        return Err("invalid detector map dimensions".into());
                    }
                    if cancelled() {
                        complete(None);
                        return Ok(false);
                    }
                    let received = start.map(|_|std::time::Instant::now());
                    #[cfg(feature = "ocr-compute")]
                    self.regions.locate(map,(dw,dh),(ow,oh),&mut self.boxes)?;
                    complete(received);
                    #[cfg(not(feature = "ocr-compute"))]
                    text_regions_pitched(
                        map,
                        stride,
                        dw,
                        dh,
                        ow,
                        oh,
                        &mut self.mask,
                        &mut self.components,
                        &mut self.boxes,
                    );
                    #[cfg(all(test, feature = "ocr-directml"))]
                    if _verify {
                        verify_detector(
                            &mut self.detector,
                            &self.tensor[..len],
                            (dw, dh),
                            (ow, oh),
                            map,
                            stride,
                            &self.boxes,
                        )?;
                    }
                    Ok(true)
                })?
        } else {
            false
        };
        #[cfg(not(feature = "ocr-gpu"))]
        let accelerated = false;
        if !accelerated {
            if cancelled() {
                return Ok(false);
            }
            if !host {
                sample_host(&mut self.tensor,&mut self.sample_x);
                if cancelled() {return Ok(false);}
            }
            let input = TensorRef::from_array_view(([1, 3, dh, dw], &self.tensor[..len]))?;
            let result = self.detector.run(ort::inputs![input]);
            complete(None);
            let output = result?;
            if cancelled() {
                return Ok(false);
            }
            let (shape, map) = output[0].try_extract_tensor::<f32>()?;
            if shape.as_ref() != [1, 1, dh as i64, dw as i64] {
                return Err("unexpected detector shape".into());
            }
            // CPU equipment inference returns a compact plane. The bitset
            // wins with AVX2 only. Other readers and pitched DML outputs
            // retain the byte path. Never reinterpret a malformed plane.
            let packed = equipment && dw % 32 == 0 && std::is_x86_feature_detected!("avx2");
            if packed {
                self.regions.locate(map, (dw, dh), (ow, oh), &mut self.boxes)?;
            } else {
                text_regions(map, dw, dh, ow, oh, &mut self.mask, &mut self.components, &mut self.boxes);
            }
            #[cfg(test)]
            if equipment && std::env::var_os("D4_REAL_CHECK_CPU_REGIONS").is_some() {
                if !packed {
                    return Err("CPU bitset comparison requires an eligible AVX2 plane".into());
                }
                let mut expected = Vec::new();
                text_regions(map, dw, dh, ow, oh, &mut self.mask, &mut self.components, &mut expected);
                if self.boxes != expected {
                    return Err("CPU region order or coordinates differ".into());
                }
                eprintln!("cpu_regions_checked {} {}", dw * dh, expected.len());
            }
        } else if cancelled() {
            return Ok(false);
        }
        for rect in &mut self.boxes {
            rect.x += region.x;
            rect.y += region.y;
        }
        drop(det);
        Ok(true)
    }

    fn recognize_detected(
        &mut self, pixels: &[u8], w: usize, h: usize, screen_height: usize, equipment: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<OcrLine>> {
        let _rec = crate::telemetry::span(if equipment { "ocr_rec" } else { "paragon_ocr_rec" });
        let mut boxes = std::mem::take(&mut self.boxes);
        let mut lower = std::mem::take(&mut self.lower_boxes);
        let lines = self.recognize(pixels, w, h, screen_height, equipment, &mut boxes, &mut lower, cancelled);
        self.boxes = boxes;
        self.lower_boxes = lower;
        lines
    }

    fn recognize(
        &mut self,
        pixels: &[u8],
        w: usize,
        h: usize,
        screen_height: usize,
        equipment: bool,
        boxes: &mut Vec<RectI>,
        lower: &mut Vec<RectI>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<OcrLine>> {
        if equipment {
            boxes.retain(|r| {
                // A narrow vertical component cannot contain an equipment label,
                // numerical affix, rarity, or one of the footer markers.
                let text = r.w * 2 >= r.h;
                if !text { crate::telemetry::count("ocr_skip_vertical"); }
                text
            });
        }
        let mut lines = Vec::with_capacity(boxes.len());
        lower.clear();
        if equipment && boxes.len() >= 24 && screen_height > 0 {
            let split = (h as f32 * 0.63) as i32;
            let upper = boxes.iter().filter(|r| r.y < split).count();
            if upper >= 10 && boxes.len() - upper >= 6 {
                boxes.retain(|rect| {
                    if rect.y < split {
                        true
                    } else {
                        lower.push(*rect);
                        false
                    }
                });
            }
        }
        self.read_rows(pixels, w, boxes, &mut lines, screen_height, equipment, RowPass::Text, cancelled)?;
        if !lower.is_empty() {
            if has_footer(&lines, screen_height, None) {
                // A loss heading ends ordinary affixes. Its signed rows
                // may straddle the split. Keep only nearby red boxes from
                // this same detection pass, not another full card read.
                let loss = lines.iter().find(|r| r.text.contains("装备时损失属性"));
                let count = lower.len();
                lower.retain(|&r| loss.is_some_and(|title| {
                    r.y > title.y && r.y <= title.y + 8 * title.h
                        && r.x >= title.x - 8 && r.x <= title.x + 3 * title.h
                        && change_ink(pixels, w, r, false)
                }));
                for _ in lower.len()..count { crate::telemetry::count("ocr_skip_after_footer"); }
            }
            if !lower.is_empty() {
                self.read_rows(pixels, w, lower, &mut lines, screen_height, equipment, RowPass::Text, cancelled)?;
            }
        }
        lines.sort_by_key(|line| (line.y, line.x));
        Ok(lines)
    }

    // A tight box can clip one stroke of ×, or include the socket as a
    // leading glyph. Retry the original row, keeping the original region for
    // icon matching and accepting only a second, complete reading.
    fn retry_multiplier(
        &mut self, pixels: &[u8], w: usize, lines: &mut [OcrLine], cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        let power = lines.iter().find(|l| l.text.contains("物品强度")).map(|l| l.x);
        for line in lines {
            let (tail, pad) = if let Some(tail) = line.text.strip_prefix('<') {
                (tail, (line.h / 4).min(line.x))
            } else if line.text.starts_with(|c: char| c.is_ascii_digit()) {
                (line.text.as_str(), (line.h / 2).min(line.x))
            } else {
                let Some(c) = line.text.chars().next() else { continue };
                if !c.is_alphabetic() || power.is_none_or(|x| line.x.abs_diff(x) > line.h as u32 / 3) {
                    continue;
                }
                let Some(tail) = line.text[c.len_utf8()..].strip_prefix(['×', 'x', 'X']) else { continue };
                (tail, -line.h * 4 / 5)
            };
            let Some((digits, name)) = tail.split_once('%') else { continue };
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit())
                || !name.ends_with("增倍") || !name.chars().all(char::is_alphabetic)
                || line.x <= 0 || line.w + pad <= line.h || cancelled()
            {
                continue;
            }
            let mut retry = [RectI {x:line.x-pad, y:line.y, w:line.w+pad, h:line.h}];
            let mut second = Vec::new();
            self.read_rows(pixels, w, &mut retry, &mut second, 0, true, RowPass::Multiplier, cancelled)?;
            if let [candidate] = second.as_slice() {
                if candidate.text.strip_prefix(['×', 'x', 'X']) == Some(tail) {
                    line.text.clone_from(&candidate.text);
                    if pad > 0 {
                        line.x = candidate.x;
                        line.w = candidate.w;
                    }
                }
            }
        }
        Ok(())
    }

    // A small red '+' can turn into a digit. Preserve the normal read,
    // including its batch padding, and retry only unsigned integer losses.
    fn retry_loss_signs(
        &mut self, pixels: &[u8], w: usize, lines: &mut [OcrLine], cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        let Some(title) = lines.iter().position(|r| r.text.contains("装备时损失属性")) else {
            return Ok(());
        };
        let heading = &lines[title];
        let mut retry = Vec::new();
        for line in &lines[title + 1..] {
            if line.y > heading.y + 8 * heading.h { break; }
            let rect = RectI { x: line.x, y: line.y, w: line.w, h: line.h };
            if line.y > heading.y && (line.x - heading.x).abs() <= 3 * heading.h
                && unsigned_loss(&line.text) && red_label(pixels, w, rect)
            {
                retry.push(rect);
            }
        }
        if retry.is_empty() { return Ok(()); }
        let mut second = Vec::new();
        self.read_rows(pixels, w, &mut retry, &mut second, 0, true, RowPass::LossSign, cancelled)?;
        for candidate in second {
            if let Some(line) = lines[title + 1..].iter_mut().find(|r| {
                (r.x, r.y, r.w, r.h) == (candidate.x, candidate.y, candidate.w, candidate.h)
            }) {
                if recovered_sign(&line.text, &candidate.text) {
                    line.text = candidate.text;
                }
            }
        }
        Ok(())
    }

    fn read_rows(
        &mut self,
        pixels: &[u8],
        w: usize,
        boxes: &mut [RectI],
        lines: &mut Vec<OcrLine>,
        screen_height: usize,
        equipment: bool,
        pass: RowPass,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        boxes.sort_by(|a, b| (a.w * b.h).cmp(&(b.w * a.h)));
        // A geometric hint can postpone right-aligned metadata, never
        // discard it. Confirm the actual level text and the card header
        // before skipping it. Ambiguity reads just the deferred rows.
        let level = if equipment && pass == RowPass::Text && screen_height == 1440 {
            level_hint(boxes, w as i32)
        } else {
            None
        };
        let mut batches = boxes.chunks(6);
        let mut deferred = false;
        let mut selected = [RectI::default(); 6];
        loop {
            let Some(original) = batches.next() else {
                if deferred || level.is_none() || has_footer(lines, screen_height, level) {
                    break;
                }
                deferred = true;
                batches = boxes.chunks(6);
                continue;
            };
            // Includes the first batch after detection, any lower rows
            // and a possible red-sign retry. infer_crop drops partial lines.
            if cancelled() { break; }
            let width = row_width;
            // Retain the model's padding context for short lines. Grouping
            // similar widths bounds the extra padding for longer lines.
            let stride = width(original.last().unwrap()).max(320);
            // Even when the widest row is deferred, keep the exact stride
            // used for this batch by the full read. It affects CTC output.
            let group = if let Some(level) = level {
                let mut n = 0;
                for &r in original {
                    if below_level(r, level, w as i32) == deferred {
                        selected[n] = r;
                        n += 1;
                    }
                }
                if n == 0 { continue; }
                &selected[..n]
            } else {
                original
            };
            let batch = Batch { rows:group, stride };
            #[cfg(feature = "ocr-compute")]
            if equipment && self.gpu.can_read(group.len(),stride) {
                let mut groups = [batch;rows::TOGETHER];
                let mut count = 1;
                #[cfg(test)]
                let stop_after_one = self.batch_completed.is_some();
                #[cfg(not(test))]
                let stop_after_one = false;
                if level.is_none() && pass == RowPass::Text && !stop_after_one {
                    for next in batches.clone().take(rows::TOGETHER-1) {
                        let stride = row_width(next.last().unwrap()).max(320);
                        if !self.gpu.can_read(next.len(),stride) {break;}
                        groups[count] = Batch {rows:next,stride};
                        count+=1;
                    }
                }
                // Commit the iterator only after successful readback. On an
                // error, resample each original group with the CPU reader.
                if self.compute_rows(pixels,w,&groups[..count],pass,lines,cancelled)? {
                    if cancelled(){ break; }
                    for _ in 1..count { batches.next(); }
                    continue;
                }
                if cancelled(){ break; }
            }
            let start = self.timing.as_ref().map(|_| std::time::Instant::now());
            let len = batch.elements();
            #[cfg(all(feature = "ocr-gpu", not(feature = "ocr-compute")))]
            let reserve = if equipment {
                self.gpu.storage_len(group.len(), stride).unwrap_or(len)
            } else { len };
            #[cfg(any(not(feature = "ocr-gpu"),feature = "ocr-compute"))]
            let reserve = len;
            self.tensor.resize(self.tensor.len().max(reserve),0.);
            let tensor=&mut self.tensor[..len];
            batch.sample(pixels,w,pass,tensor,&mut self.sample_x);
            if cancelled(){break;}
            let shape = [group.len(), 3, 48, stride];
            if equipment {
                for _ in group { telemetry::count("ocr_rec_line"); }
            }
            match pass {
                RowPass::Text => {}
                RowPass::LossSign => telemetry::count("ocr_loss_sign_batch"),
                RowPass::Multiplier => telemetry::count("ocr_multiplier_batch"),
            }
            let results = {
                let _infer = crate::telemetry::span(if equipment { "ocr_rec_model" } else { "paragon_ocr_rec_model" });
                let infer = start.map(|_| std::time::Instant::now());
                #[cfg(all(feature = "ocr-gpu",not(feature = "ocr-compute")))]
                let tokens = if equipment {
                    self.gpu.read(&self.tensor[..reserve], group.len(), stride, self.alphabet.len(), cancelled)?
                } else { None };
                #[cfg(all(feature = "ocr-gpu",not(feature = "ocr-compute")))]
                let result = match tokens {
                    Some(tokens) => {
                        #[cfg(all(test, feature = "ocr-directml"))]
                        self.gpu.check_tokens(&mut self.recognizer, shape, &self.tensor[..len], self.alphabet.len(), tokens.steps, &tokens.values)?;
                        Ok(Recognition::Tokens(tokens))
                    }
                    None if cancelled() => {
                        // Subcalls may have finished. Preserve their elapsed
                        // time without counting an incomplete logical batch.
                        if let (Some(t), Some(start), Some(infer)) = (&mut self.timing, start, infer) {
                            t.sampling_us += (infer - start).as_micros() as u64;
                            t.recognition_us += infer.elapsed().as_micros() as u64;
                        }
                        break;
                    }
                    None => cpu_recognition(&mut self.recognizer, shape, &self.tensor[..len]),
                };
                #[cfg(any(not(feature = "ocr-gpu"),feature = "ocr-compute"))]
                let result = cpu_recognition(&mut self.recognizer, shape, &self.tensor[..len]);
                if let (Some(t), Some(start), Some(infer)) = (&mut self.timing, start, infer) {
                    t.sampling_us += (infer - start).as_micros() as u64;
                    t.record_batch(pass, group.len(), stride, infer.elapsed().as_micros() as u64);
                }
                result?
            };
            // Stop a protocol test at a completed model call, independently
            // of how many cancellation checks preceded it.
            #[cfg(test)]
            if let Some(flag) = self.batch_completed.take() {
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            // No text from this generation may reach the consumer. Avoid CTC
            // decoding, string allocation and normalization of obsolete rows.
            if cancelled() {
                #[cfg(all(feature = "ocr-gpu", not(feature = "ocr-compute")))]
                if matches!(results, Recognition::Tokens(_)) {
                    telemetry::count("ocr_gpu_batch_cancelled");
                }
                break;
            }
            let _decode = crate::telemetry::span(if equipment { "ocr_rec_decode" } else { "paragon_ocr_rec_decode" });
            let decode = start.map(|_| std::time::Instant::now());
            match results {
                Recognition::Scores(outputs) => {
                    let (shape, scores) = outputs[0].try_extract_tensor::<f32>()?;
                    if shape.len() != 3 || shape[0] != group.len() as i64
                        || shape[1] <= 0 || shape[2] != self.alphabet.len() as i64 {
                        return Err("recognition model/dictionary mismatch".into());
                    }
                    let classes = self.alphabet.len();
                    for (rect, seq) in group.iter().zip(scores.chunks_exact(shape[1] as usize * classes)) {
                        let symbols = seq.chunks_exact(classes).map(winner);
                        decode_line(rect, &self.alphabet, symbols, lines);
                    }
                }
                #[cfg(all(feature = "ocr-gpu",not(feature = "ocr-compute")))]
                Recognition::Tokens(tokens) => {
                    for (rect, seq) in group.iter().zip(tokens.values.chunks_exact(tokens.steps)) {
                        decode_line(rect, &self.alphabet, seq.iter().map(|&id| id as usize), lines);
                    }
                }
            }
            if let (Some(t), Some(decode)) = (&mut self.timing, decode) {
                t.decoding_us += decode.elapsed().as_micros() as u64;
            }
        }
        Ok(())
    }
}

// Tiny loss text can be nearly black in the blue and green channels.
// Never re-read a signed value, percentage, multiplier or socket count.
fn unsigned_loss(text: &str) -> bool {
    let raw = text.trim().trim_start_matches(['。', '·', '•']).trim_start();
    raw.starts_with(|c: char| c.is_ascii_digit()) && !raw.contains(['%', '.', '+', '-'])
}

fn recovered_sign(first: &str, retry: &str) -> bool {
    if !unsigned_loss(first) { return false; }
    let compact = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let a = compact(first);
    let b = compact(retry);
    let original = a.trim_start_matches(['。', '·', '•']);
    let Some(rest) = b.trim_start_matches(['。', '·', '•']).strip_prefix('+') else { return false; };
    rest.starts_with(|c: char| c.is_ascii_digit()) && rest.chars().any(char::is_alphabetic)
        && (original == rest || original.get(1..) == Some(rest))
}

fn enhance_red_text(dst: &mut [f32], width: usize, stride: usize) {
    let plane = dst.len() / 3;
    let (blue, rest) = dst.split_at_mut(plane);
    let (green, red) = rest.split_at_mut(plane);
    for ((b, g), r) in blue.chunks_exact_mut(stride)
        .zip(green.chunks_exact_mut(stride))
        .zip(red.chunks_exact_mut(stride))
    {
        for ((b, g), r) in b[..width].iter_mut().zip(g).zip(r) {
            let v = ((*r - b.max(*g)) * 1.65 - 1.).clamp(-1., 1.);
            *b = v;
            *g = v;
            *r = v;
        }
    }
}

fn red_label(pixels: &[u8], pitch: usize, rect: RectI) -> bool {
    if rect.h > 20 || rect.w < 4 * rect.h { return false; }
    let mut ink = 0;
    let mut other = 0;
    for y in rect.y..rect.y + rect.h {
        let start = (y as usize * pitch + rect.x as usize) * 4;
        for p in pixels[start..start + rect.w as usize * 4].chunks_exact(4) {
            let minor = p[1].max(p[0]);
            if p[2] >= 80 && minor < p[2] / 2 {
                ink += 1;
            } else if minor >= 112 {
                other += 1;
                if other > rect.h { return false; }
            }
        }
    }
    ink >= rect.w
}

fn detector_size(region: RectI, source_height: usize) -> (usize, usize) {
    let dimension = |n| {
        let pixels = n as usize * EQUIPMENT_DETECTOR_HEIGHT / source_height;
        ((pixels + 16) / 32).max(1) * 32
    };
    (dimension(region.w), dimension(region.h))
}

fn equipment_detector_crop(pixels: &[u8], pitch: usize, card: RectI, screen_height: usize) -> RectI {
    let scale = |n: usize| (n * screen_height / 1152).max(1);
    let edge = scale(23);
    let context = scale(17);
    let limit = scale(140);
    let height = card.h as usize;
    if pitch <= edge * 2 || height <= limit * 2 {
        return card;
    }
    // The locator adds four samples of padding on both sides.
    // Leave at least half of that padding in the detector input.
    let inset = (screen_height / 192) as i32;
    let has_ink = |y: usize| {
        let row = &pixels[y * pitch * 4..][..pitch * 4];
        let light = |x: usize| *row[x * 4..x * 4 + 3].iter().max().unwrap();
        (edge..pitch - edge).filter(|&x| {
            let value = light(x);
            value >= 74 && value.saturating_sub(light(x - 2).min(light(x + 2))) >= 26
        }).take(4).count() == 4
    };
    // Find quiet space at the outer edges only. Keep context around the first
    // and last ink rows.
    let top = (0..limit).find(|&y| has_ink(y)).unwrap_or(0).saturating_sub(context);
    let bottom = (height - limit..height).rev().find(|&y| has_ink(y))
        .map_or(height, |y| (y + context + 1).min(height));
    RectI { x: inset, y: top as i32, w: card.w - inset * 2, h: (bottom - top) as i32 }
}

// Only compare the color of the detected text region. Dark brown panels,
// gold stars and gray affix labels are not positive or negative deltas.
pub(crate) fn change_ink(pixels: &[u8], pitch: usize, r: RectI, gain: bool) -> bool {
    if pitch == 0 || r.x < 0 || r.y < 0 || r.w <= 0 || r.h <= 0
        || (r.x + r.w) as usize > pitch || (r.y + r.h) as usize > pixels.len() / 4 / pitch {
        return false;
    }
    let mut needed = (r.h / 2).max(6);
    for y in r.y..r.y + r.h {
        let start = (y as usize * pitch + r.x as usize) * 4;
        for pixel in pixels[start..start + r.w as usize * 4].chunks_exact(4) {
            let (major, minor) = if gain { (pixel[1], pixel[2]) } else { (pixel[2], pixel[1]) };
            if major >= 120 && minor.max(pixel[0]) < major / 2 {
                needed -= 1;
                if needed == 0 { return true; }
            }
        }
    }
    false
}

// Only the small right-hand column below the level can be deferred.
// Keep all body rows, loss rows, socket descriptions and adjacent cards.
fn below_level(r: RectI, level: RectI, width: i32) -> bool {
    r.y > level.y + level.h / 2
        && r.x >= width * 2 / 5
        && (r.x + r.w - level.x - level.w).abs() < level.h / 2
}

fn level_hint(boxes: &[RectI], width: i32) -> Option<RectI> {
    boxes.iter().copied().filter(|r| {
        r.x * 5 >= width * 3 && r.y * 5 >= width * 3
            && r.x + r.w > width * 4 / 5
            && r.w * 2 >= r.h * 7 && r.w * 2 <= r.h * 11
            && r.w * 5 >= width && r.w * 3 <= width
    }).filter(|&r| {
        boxes.iter().filter(|&&b| below_level(b, r, width)).take(2).count() == 2
    }).min_by_key(|r| r.y)
}

fn level_line(line: &OcrLine, rect: RectI) -> bool {
    if (line.x, line.y, line.w, line.h) != (rect.x, rect.y, rect.w, rect.h) {
        return false;
    }
    let text: String = line.text.chars().filter(|c| !c.is_whitespace()).collect();
    text.strip_prefix("需要等级").is_some_and(|suffix| {
        let value = suffix.strip_prefix([':', '：']).unwrap_or(suffix);
        value.bytes().all(|c| c.is_ascii_digit()) && value.parse::<u8>().is_ok_and(|n| (1..=100).contains(&n))
    })
}

fn has_footer(lines: &[OcrLine], height: usize, level: Option<RectI>) -> bool {
    let mut powers = lines.iter().filter(|row| {
        let s: String = row.text.chars().filter(|c| !c.is_whitespace()).collect();
        s.strip_suffix("物品强度")
            .is_some_and(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit()))
    });
    let Some(power) = powers.next() else {
        return false;
    };
    if powers.next().is_some() {
        return false;
    }
    let scale = height as f32 / 1152.;
    lines.iter().any(|r| {
        r.y < power.y
            && ((power.y - r.y) as f32) < 37. * scale
            && ((r.x - power.x).abs() as f32) < 18. * scale
            && ["先祖", "传奇", "暗金", "神话", "稀有", "魔法", "普通"]
                .iter()
                .any(|name| r.text.contains(name))
    }) && lines.iter().any(|r| {
        r.y > power.y + power.h.max((80. * scale) as i32)
            && r.x >= power.x - 8
            && r.x <= power.x + (height as f32 * 0.34) as i32
            && level.is_none_or(|hint| level_line(r, hint))
            && matches!(
                r.text
                    .chars()
                    .filter(|c| c.is_alphabetic())
                    .collect::<String>()
                    .as_str(),
                "装备时损失属性" | "需要等级" | "空插槽" | "账号绑定" | "出售价格" | "耐久度"
            )
    })
}

// SSE2 is part of the Windows x64 baseline. Keep the first maximum for CTC ties.
fn argmax_sse2(row: &[f32]) -> usize {
    use std::arch::x86_64::*;
    let end = row.len() / 4 * 4;
    unsafe {
        let mut v = _mm_set1_ps(f32::NEG_INFINITY);
        for i in (0..end).step_by(4) {
            v = _mm_max_ps(v, _mm_loadu_ps(row.as_ptr().add(i)));
        }
        let mut lanes = [0.; 4];
        _mm_storeu_ps(lanes.as_mut_ptr(), v);
        let max = lanes
            .iter()
            .chain(&row[end..])
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let m = _mm_set1_ps(max);
        for i in (0..end).step_by(4) {
            let bits = _mm_movemask_ps(_mm_cmpeq_ps(_mm_loadu_ps(row.as_ptr().add(i)), m));
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
        }
        end + row[end..].iter().position(|&x| x == max).unwrap_or(0)
    }
}

#[target_feature(enable = "avx2")]
fn argmax_avx2(row: &[f32]) -> usize {
    use std::arch::x86_64::*;
    let end = row.len() / 8 * 8;
    // Each load below is within a complete block of eight scores.
    unsafe {
        let mut v = _mm256_set1_ps(f32::NEG_INFINITY);
        for i in (0..end).step_by(8) {
            v = _mm256_max_ps(v, _mm256_loadu_ps(row.as_ptr().add(i)));
        }
        let mut lanes = [0.; 8];
        _mm256_storeu_ps(lanes.as_mut_ptr(), v);
        let max = lanes.iter().chain(&row[end..]).copied().fold(f32::NEG_INFINITY, f32::max);
        let m = _mm256_set1_ps(max);
        for i in (0..end).step_by(8) {
            let bits = _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_EQ_OQ>(_mm256_loadu_ps(row.as_ptr().add(i)), m));
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
        }
        end + row[end..].iter().position(|&x| x == max).unwrap_or(0)
    }
}

const DETECTOR_NORMALIZATION: [[f32; 256]; 3] = normalization(true);
const RECOGNIZER_NORMALIZATION: [[f32; 256]; 3] = normalization(false);

// Cache the eight horizontal indices and fractions once for all rows.
// A contiguous run can use two overlapping loads per source row instead
// of gathers. Edge replication and arbitrary resampling still use indices.
struct SampleBlock {
    left: [i32; 8],
    fraction: [f32; 8],
    contiguous: bool,
}

impl SampleBlock {
    fn new(size: i32, width: usize, start: usize) -> Self {
        let mut left = [0; 8];
        let mut fraction = [0.; 8];
        for lane in 0..(width - start).min(8) {
            let (l, _, f) = sample_axis(size, width, start + lane);
            left[lane] = l as i32;
            fraction[lane] = f;
        }
        let contiguous = width - start >= 8 && left[0] < size - 8
            && left.iter().enumerate().all(|(i, &x)| x == left[0] + i as i32);
        Self { left, fraction, contiguous }
    }
}

// Gather eight BGRA samples into planar channels. Preserve the scalar mix
// order (no FMA) and exactly the same half-up rounding as the SSE2 path.
#[target_feature(enable = "avx2")]
unsafe fn sample_row_avx2(
    a: &[u8],
    b: &[u8],
    fy: f32,
    xs: &[SampleBlock],
    blue: &mut [f32],
    green: &mut [f32],
    red: &mut [f32],
    normalization: &[[f32; 256]; 3],
) {
    use std::arch::x86_64::*;
    let fy = _mm256_set1_ps(fy);
    let half = _mm256_set1_ps(0.5);
    let mask = _mm256_set1_epi32(255);
    for (block, group) in xs.iter().enumerate() {
        let fx = _mm256_loadu_ps(group.fraction.as_ptr());
        let (tl, tr, bl, br) = if group.contiguous {
            // The last neighbour is pixel left[0]+8, strictly inside both
            // equally wide rows. An unaligned load consumes eight pixels.
            let x = group.left[0] as usize * 4;
            let pair = |row: &[u8]| {
                let p = row.as_ptr().add(x);
                (_mm256_loadu_si256(p.cast()), _mm256_loadu_si256(p.add(4).cast()))
            };
            let (tl, tr) = pair(a);
            let (bl, br) = pair(b);
            (tl, tr, bl, br)
        } else {
            let left = _mm256_loadu_si256(group.left.as_ptr().cast());
            let right = _mm256_min_epi32(
                _mm256_add_epi32(left, _mm256_set1_epi32(1)),
                _mm256_set1_epi32((a.len() / 4 - 1) as i32),
            );
            (
                _mm256_i32gather_epi32::<4>(a.as_ptr().cast(), left),
                _mm256_i32gather_epi32::<4>(a.as_ptr().cast(), right),
                _mm256_i32gather_epi32::<4>(b.as_ptr().cast(), left),
                _mm256_i32gather_epi32::<4>(b.as_ptr().cast(), right),
            )
        };
        let mix = |u, v, f| _mm256_add_ps(u, _mm256_mul_ps(_mm256_sub_ps(v, u), f));
        macro_rules! channel {
            ($bits:literal,$dst:ident,$i:literal) => {{
                let unpack = |pixels| _mm256_cvtepi32_ps(_mm256_and_si256(mask, _mm256_srli_epi32::<$bits>(pixels)));
                let value = mix(
                    mix(unpack(tl), unpack(tr), fx),
                    mix(unpack(bl), unpack(br), fx),
                    fy,
                );
                let int = _mm256_cvttps_epi32(value);
                let frac = _mm256_sub_ps(value, _mm256_cvtepi32_ps(int));
                let rounded = _mm256_sub_epi32(int, _mm256_castps_si256(_mm256_cmp_ps::<_CMP_GE_OQ>(frac, half)));
                let plane = _mm256_i32gather_ps::<4>(normalization[$i].as_ptr(), _mm256_and_si256(mask, rounded));
                _mm256_storeu_ps($dst.as_mut_ptr().add(8 * block), plane);
            }};
        }
        channel!(0, blue, 0);
        channel!(8, green, 1);
        channel!(16, red, 2);
    }
}

const fn normalization(detector: bool) -> [[f32; 256]; 3] {
    let mut table = [[0.; 256]; 3];
    let mut c = 0;
    while c < 3 {
        let mut i = 0;
        while i < 256 {
            let byte = i as f32;
            table[c][i] = if detector {
                (byte / 255. - [0.485, 0.456, 0.406][c]) / [0.229, 0.224, 0.225][c]
            } else {
                byte * (2. / 255.) - 1.
            };
            i += 1;
        }
        c += 1;
    }
    table
}

fn row_width(rect: &RectI) -> usize {
    ((48 * rect.w + rect.h - 1) / rect.h).clamp(1, 3200) as usize
}

fn sample_axis(size: i32, n: usize, i: usize) -> (usize,usize,f32) {
    let p = ((i as f32 + 0.5) * size as f32 / n as f32 - 0.5).clamp(0., (size - 1) as f32);
    (p as usize, (p as usize + 1).min(size as usize - 1), p.fract())
}

// The game renders horizontal text. Keep its native BGR channel order and use
// pixel-centred bilinear sampling for both detector and recognizer tensors.
fn sample(
    src: &[u8],
    pitch: usize,
    rect: RectI,
    width: usize,
    height: usize,
    stride: usize,
    dst: &mut [f32],
    xs: &mut Vec<SampleBlock>,
    normalization: &[[f32; 256]; 3],
) {
    use std::arch::x86_64::*;
    let axis = sample_axis;
    xs.clear();
    xs.extend((0..width).step_by(8).map(|x| SampleBlock::new(rect.w, width, x)));
    let (blue, rest) = dst.split_at_mut(stride * height);
    let (green, red) = rest.split_at_mut(stride * height);
    // AVX2 uses signed indices scaled by four. Check the gather bounds
    // once per tensor rather than on each row.
    let vectorized = if std::is_x86_feature_detected!("avx2")
        && width <= stride && rect.w <= i32::MAX / 4
        && xs.iter().all(|group| group.left.iter().all(|&x| (0..rect.w).contains(&x)))
    {
        width / 8 * 8
    } else {
        0
    };
    for y in 0..height {
        let (a, b, fy) = axis(rect.h, height, y);
        let row = |sy| {
            let start = ((rect.y as usize + sy) * pitch + rect.x as usize) * 4;
            &src[start..start + rect.w as usize * 4]
        };
        let (a, b) = (row(a), row(b));
        let range = y * stride..(y + 1) * stride;
        let (blue, green, red) = (&mut blue[range.clone()], &mut green[range.clone()], &mut red[range]);
        // SSE2 processes BGRA together. Alpha is discarded, as before.
        unsafe {
            if vectorized != 0 {
                sample_row_avx2(a, b, fy, &xs[..vectorized / 8], blue, green, red, normalization);
            }
            let zero = _mm_setzero_si128();
            let half = _mm_set1_ps(0.5);
            let fy = _mm_set1_ps(fy);
            let pixel = |row: &[u8], offset: usize| {
                let bgra = _mm_cvtsi32_si128(i32::from_le_bytes(row[offset..][..4].try_into().unwrap()));
                _mm_cvtepi32_ps(_mm_unpacklo_epi16(_mm_unpacklo_epi8(bgra, zero), zero))
            };
            let mix = |a, b, f| _mm_add_ps(a, _mm_mul_ps(_mm_sub_ps(b, a), f));
            for x in vectorized..width {
                let group = &xs[x / 8];
                let left = group.left[x % 8] as usize;
                let (l, r) = (left * 4, (left + 1).min(rect.w as usize - 1) * 4);
                let fx = group.fraction[x % 8];
                let fx = _mm_set1_ps(fx);
                let top = mix(pixel(a, l), pixel(a, r), fx);
                let bottom = mix(pixel(b, l), pixel(b, r), fx);
                let value = mix(top, bottom, fy);
                // Round positive samples as f32::round does, including ties.
                let integer = _mm_cvttps_epi32(value);
                let fraction = _mm_sub_ps(value, _mm_cvtepi32_ps(integer));
                let rounded = _mm_sub_epi32(integer, _mm_castps_si128(_mm_cmpge_ps(fraction, half)));
                let packed = _mm_packs_epi32(rounded, zero);
                let [b, g, r, _] = _mm_cvtsi128_si32(_mm_packus_epi16(packed, zero)).to_le_bytes();
                blue[x] = normalization[0][b as usize];
                green[x] = normalization[1][g as usize];
                red[x] = normalization[2][r as usize];
            }
        }
        blue[width..].fill(0.);
        green[width..].fill(0.);
        red[width..].fill(0.);
    }
}

// The mask has a zero border, so a run can expand to either end of its row.
fn take_run(mask: &mut [u8], seed: usize) -> (usize, usize) {
    let (mut left, mut right) = (seed, seed);
    while mask[left - 1] != 0 {
        left -= 1;
    }
    while mask[right + 1] != 0 {
        right += 1;
    }
    mask[left..=right].fill(0);
    (left, right)
}

#[cfg(all(test, feature = "ocr-directml"))]
fn verify_detector(
    cpu: &mut Session,
    tensor: &[f32],
    (w, h): (usize, usize),
    (ow, oh): (usize, usize),
    actual: &[f32],
    pitch: usize,
    boxes: &[RectI],
) -> Result<()> {
    let input = TensorRef::from_array_view(([1, 3, h, w], tensor))?;
    let reference = cpu.run(ort::inputs![input])?;
    let (shape, map) = reference[0].try_extract_tensor::<f32>()?;
    if shape.as_ref() != [1, 1, h as i64, w as i64] || actual.len() != pitch * h || pitch < w {
        return Err("detector comparison dimensions differ".into());
    }
    for (a, b) in actual.chunks_exact(pitch).zip(map.chunks_exact(w)) {
        if a[..w]
            .iter()
            .zip(b)
            .any(|(&v, &t)| !v.is_finite() || !t.is_finite() || (v > 0.3) != (t > 0.3))
        {
            return Err("CPU and GPU text masks differ".into());
        }
        #[cfg(feature = "ocr-compute")]
        if a[..w].iter().zip(b).any(|(&v, &t)| v.to_bits() != t.to_bits()) {
            return Err("GPU detector probabilities differ from the CPU reference".into());
        }
    }
    let mut expected = Vec::new();
    text_regions(map, w, h, ow, oh, &mut Vec::new(), &mut Vec::new(), &mut expected);
    if expected != boxes {
        return Err("CPU and GPU text rectangles differ".into());
    }
    Ok(())
}

fn text_regions(
    map: &[f32], w: usize, h: usize, ow: usize, oh: usize,
    mask: &mut Vec<u8>, queue: &mut Vec<(usize, usize)>, boxes: &mut Vec<RectI>,
) {
    text_regions_pitched(map,w,w,h,ow,oh,mask,queue,boxes)
}

fn text_regions_pitched(
    map: &[f32],
    pitch: usize,
    w: usize,
    h: usize,
    ow: usize,
    oh: usize,
    mask: &mut Vec<u8>,
    queue: &mut Vec<(usize, usize)>,
    boxes: &mut Vec<RectI>,
) {
    let stride = w + 2;
    mask.clear();
    mask.resize(stride + 1, 0);
    for row in map.chunks_exact(pitch).take(h) {
        mask.extend(row[..w].iter().map(|&v| u8::from(v > 0.3)));
        mask.extend([0, 0]);
    }
    mask.resize((h + 2) * stride, 0);
    queue.clear();
    boxes.clear();
    let mut cursor = stride + 1;
    while let Some(offset) = mask[cursor..].iter().position(|&v| v != 0) {
        let seed = cursor + offset;
        let (mut l, mut r, mut t, mut b) = (seed % stride - 1, seed % stride - 1, seed / stride - 1, seed / stride - 1);
        queue.push(take_run(mask, seed));
        while let Some((start, end)) = queue.pop() {
            let y = start / stride - 1;
            l = l.min(start % stride - 1);
            r = r.max(end % stride - 1);
            t = t.min(y);
            b = b.max(y);
            // Include the diagonal neighbour at each end for 8-connectivity.
            for row in [start - stride, start + stride] {
                let mut i = row - 1;
                let last = row + (end - start) + 1;
                while i <= last {
                    if mask[i] != 0 {
                        let run = take_run(mask, i);
                        queue.push(run);
                        i = run.1;
                    }
                    i += 1;
                }
            }
        }
        cursor = seed + 1;
        text_box(map,pitch,(w,h),(ow,oh),[l,r,t,b],boxes);
    }
}

fn text_box(map:&[f32],pitch:usize,(w,h):(usize,usize),(ow,oh):(usize,usize),[l,r,t,b]:[usize;4],boxes:&mut Vec<RectI>) {
    if r - l < 3 || b - t < 3 {
        return;
    }
    let score: f32 = (t..=b)
        .map(|y| map[y * pitch + l..=y * pitch + r].iter().sum::<f32>())
        .sum();
    if !score.is_finite() || score < 0.6 * ((b - t + 1) * (r - l + 1)) as f32 {
        return;
    }
    let (bw, bh) = ((r - l) as f32, (b - t) as f32);
    let pad = 0.75 * bw * bh / (bw + bh);
    let coord = |v: f32, dim: usize, orig: usize| {
        (v * orig as f32 / dim as f32)
            .clamp(0., (orig - 1) as f32)
            .round() as i32
    };
    let x = coord(l as f32 - pad, w, ow);
    let y = coord(t as f32 - pad, h, oh);
    let right = coord(r as f32 + pad, w, ow);
    let bottom = coord(b as f32 + pad, h, oh);
    if right > x && bottom > y {
        boxes.push(RectI {
            x,
            y,
            w: right - x + 1,
            h: bottom - y + 1,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_blocks_preserve_axis_and_never_load_past_the_last_neighbour() {
        // Index arithmetic only. Include partial blocks, replicated edge
        // pixels and non-integral ratios without constructing any images.
        for size in (1..=32).chain([319, 320, 544, 1280, 3200, 65535]) {
            for width in (1..=32).chain([319, 320, 321, 544, 1280, 3200]) {
                for start in (0..width).step_by(8) {
                    let group = SampleBlock::new(size, width, start);
                    let mut direct = width - start >= 8;
                    for lane in 0..(width - start).min(8) {
                        let (l, r, f) = sample_axis(size, width, start + lane);
                        assert_eq!(group.left[lane] as usize, l);
                        assert_eq!((l + 1).min(size as usize - 1), r);
                        assert_eq!(group.fraction[lane].to_bits(), f.to_bits());
                        direct &= l == group.left[0] as usize + lane && r == l + 1;
                    }
                    assert_eq!(group.contiguous, direct);
                    if direct { assert!(group.left[0] + 8 < size); }
                }
            }
        }
    }

    #[test]
    fn model_accounting_separates_full_fallback_and_targeted_retries() {
        let mut work = ModelTiming::default();
        work.detector_runs += 1;
        work.record_batch(RowPass::Text, 6, 320, 10);
        work.record_batch(RowPass::Text, 3, 480, 20);
        assert_eq!(work.fallback_batches, 0);
        work.detector_runs += 1;
        work.record_batch(RowPass::Text, 4, 320, 30);
        work.record_batch(RowPass::LossSign, 2, 320, 4);
        work.record_batch(RowPass::Multiplier, 1, 320, 5);
        assert_eq!(work.recognition_us, 69);
        assert_eq!((work.fallback_recognition_us, work.loss_sign_us, work.multiplier_us), (30, 4, 5));
        assert_eq!((work.detector_runs, work.batches.len()), (2, 5));
        assert_eq!((work.fallback_batches, work.loss_sign_batches, work.multiplier_batches), (1, 1, 1));
        assert_eq!(work.batches[1], (3, 480));
    }

    #[test]
    #[ignore = "real equipment cards, requires packaged ONNX Runtime"]
    fn equipment_ocr_latency_replay() {
        use std::{
            hash::{DefaultHasher, Hash, Hasher},
            time::Instant,
        };
        let mut engine = OcrWorker::start(Path::new("../../data/assets/ocr")).unwrap();
        let mut loc = crate::affix_card::CardLocator::default();
        let mut total = 0;
        let mut digest = DefaultHasher::new();
        let mut times = Vec::new();
        for (file, x) in [
            ("chest-leg", 1945),
            ("chest-rare", 2018),
            ("set-damage", 1870),
            ("helm-combo", 1850),
            ("helm-equipped", 1992),
            ("eternal-helm", 1992),
            ("eternal-pants", 1992),
            ("eternal-hammer", 1992),
        ] {
            let mut image = image::open(format!("../../test/fixtures/equipment/{file}.png"))
                .unwrap()
                .into_rgba8();
            for pix in image.pixels_mut() {
                pix.0.swap(0, 2);
            }
            let size = (image.width() as usize, image.height() as usize);
            let cards = loc.find::<false>(image.as_raw(), size, x).unwrap();
            let mut pair = Vec::new();
            for rect in [Some(cards.hovered), cards.equipped].into_iter().flatten() {
                let mut crop = Vec::new();
                for y in rect.y..rect.y + rect.h {
                    let start = (y as usize * size.0 + rect.x as usize) * 4;
                    crop.extend_from_slice(&image.as_raw()[start..start + rect.w as usize * 4]);
                }
                let start = Instant::now();
                let result = engine
                    .read_crop_with_trace(rect, size.1, &crop, true, true)
                    .unwrap()
                    .unwrap();
                let first = start.elapsed().as_micros();
                let bytes = serde_json::to_vec(&result.lines).unwrap();
                bytes.hash(&mut digest);
                total += result.lines.len();
                pair.push((rect, crop, bytes, first, result.timing.unwrap()));
            }
            for (i, (rect, crop, bytes, first, trace)) in pair.iter().enumerate() {
                let start = Instant::now();
                let again = engine.read_crop(*rect, size.1, crop, true).unwrap().unwrap();
                let second = start.elapsed().as_micros();
                assert_eq!(&serde_json::to_vec(&again.lines).unwrap(), bytes);
                assert!(!again.lines.is_empty());
                times.extend([*first, second]);
                println!("replay {file} {i} {first} {second} {trace}");
            }
        }
        assert_eq!(times.len(), 24);
        times.sort_unstable();
        let mean = times.iter().sum::<u128>() as f64 / times.len() as f64;
        let median = (times[11] + times[12]) as f64 / 2.;
        println!("ocr lines={total} digest={:016x} mean_us={mean:.1} p50_us={median:.1} p95_us={}", digest.finish(), times[22]);
    }

    #[test]
    fn metadata_needs_an_exact_level_below_a_unique_header() {
        let level = RectI { x: 366, y: 434, w: 133, h: 28 };
        let price = RectI { x: 281, y: 486, w: 217, h: 31 };
        let durability = RectI { x: 325, y: 519, w: 173, h: 31 };
        let body = RectI { x: 72, y: 312, w: 233, h: 28 };
        assert_eq!(level_hint(&[price, body, level, durability], 533), Some(level));
        assert_eq!(level_hint(&[price, body, level], 533), None);
        assert!(below_level(price, level, 533));
        for r in [body, level, RectI { x: 75, y: 520, w: 425, h: 31 }, RectI { x: 246, ..price }] {
            assert!(!below_level(r, level, 533));
        }

        let line = |text: &str, r: RectI| OcrLine {
            text: text.into(), x: r.x, y: r.y, w: r.w, h: r.h,
        };
        let power = RectI { x: 42, y: 176, w: 154, h: 31 };
        let kind = RectI { y: 142, ..power };
        let mut lines = vec![line("稀有胸甲", kind), line("850物品强度", power), line("需要等级: 70", level)];
        assert!(has_footer(&lines, 1440, Some(level)));
        assert!(!has_footer(&lines, 1440, Some(RectI { x: 365, ..level })));
        for text in ["需要等级", "需要等级:0", "需要等级:+70", "需要等级:101", "出售价格:70", "空插槽"] {
            lines[2] = line(text, level);
            assert!(!has_footer(&lines, 1440, Some(level)), "{text}");
        }
        lines[2] = line("需要等级：70", level);
        assert!(has_footer(&lines, 1440, Some(level)));
        lines.push(line("900物品强度", power));
        assert!(!has_footer(&lines, 1440, Some(level)));
        lines.pop();
        lines.remove(0);
        assert!(!has_footer(&lines, 1440, Some(level)));
    }

    #[test]
    fn loss_retry_preserves_a_signed_read_and_requires_same_number_and_label() {
        assert!(recovered_sign("43怒气回复", "+3怒气回复"));
        assert!(recovered_sign("·3 怒气回复", "+3怒气回复"));
        assert!(!recovered_sign("+43怒气回复", "+3怒气回复"));
        assert!(!recovered_sign("43怒气回复", "+2怒气回复"));
        assert!(!recovered_sign("43怒气回复", "+3生命上限"));
        for other in ["6.8%资源消耗减免", "x28%暴击伤害增倍", "插槽(2)", "-3怒气回复"] {
            assert!(!unsigned_loss(other));
        }
    }

    #[test]
    fn small_red_labels_exclude_mixed_rows_and_keep_the_recognizer_padding() {
        let row = RectI { x: 0, y: 0, w: 60, h: 12 };
        let mut pixels = [18, 24, 32, 255].repeat(60 * 24);
        pixels[4 * 60 * 4..6 * 60 * 4].chunks_exact_mut(4).for_each(|p| p[2] = 150);
        assert!(red_label(&pixels, 60, row));
        assert!(!red_label(&pixels, 60, RectI { w: 35, ..row }));
        assert!(!red_label(&pixels, 60, RectI { h: 23, ..row }));
        pixels[..20 * 4].fill(220);
        assert!(!red_label(&pixels, 60, row));
        let mut tensor = [-0.9, -0.6, 0., -0.8, -0.6, 0., 0.7, -0.6, 0.];
        enhance_red_text(&mut tensor, 2, 3);
        assert_eq!(tensor, [1., -1., 0., 1., -1., 0., 1., -1., 0.]);
    }

    #[test]
    fn equipment_detector_trims_only_outer_quiet_rows() {
        let pitch = 440;
        let height = 810;
        let card = RectI { x: 0, y: 0, w: pitch as i32, h: height as i32 };
        let mut pixels = vec![20; pitch * height * 4];
        let inset = RectI { x: 6, w: 428, ..card };
        assert_eq!(equipment_detector_crop(&pixels, pitch, card, 1152), inset);

        for y in [65, 66, 743, 744] {
            for x in (42..108).step_by(5) {
                // Red comparison text must also keep the detector edge open.
                pixels[(y * pitch + x) * 4 + 2] = 150;
            }
        }
        let cropped = equipment_detector_crop(&pixels, pitch, card, 1152);
        assert_eq!(cropped, RectI { y: 48, h: 714, ..inset });
        assert_eq!(detector_size(cropped, EQUIPMENT_DETECTOR_HEIGHT), (416, 704));
    }

    #[test]
    fn sampled_pixels_keep_scalar_bilinear_rounding_and_clear_padding() {
        let pixels: Vec<u8> = (0..11 * 9 * 4).map(|i| (i * i + 29 * i) as u8).collect();
        let rect = RectI { x: 1, y: 2, w: 7, h: 6 };
        for (width, height) in [(4, 3), (9, 7), (7, 6), (8, 48), (32, 9), (63, 48), (480, 48)] {
            let stride = width + 2;
            let mut tensor = vec![1.; 3 * stride * height];
            sample(&pixels, 11, rect, width, height, stride, &mut tensor, &mut Vec::new(), &DETECTOR_NORMALIZATION);
            let coord = |i, size: i32, n| {
                ((i as f32 + 0.5) * size as f32 / n as f32 - 0.5).clamp(0., (size - 1) as f32)
            };
            for (c, channel) in tensor.chunks_exact(stride * height).enumerate() {
                for (y, row) in channel.chunks_exact(stride).enumerate() {
                    let sy = coord(y, rect.h, height);
                    for (x, &actual) in row[..width].iter().enumerate() {
                        let sx = coord(x, rect.w, width);
                        let pixel = |x, y| f32::from(pixels[((y + 2) * 11 + x + 1) * 4 + c]);
                        let (l, r) = (sx as usize, (sx as usize + 1).min(rect.w as usize - 1));
                        let (t, b) = (sy as usize, (sy as usize + 1).min(rect.h as usize - 1));
                        let top = pixel(l, t) + (pixel(r, t) - pixel(l, t)) * sx.fract();
                        let bottom = pixel(l, b) + (pixel(r, b) - pixel(l, b)) * sx.fract();
                        let value = (top + (bottom - top) * sy.fract()).round();
                        let expected = (value / 255. - [0.485, 0.456, 0.406][c]) / [0.229, 0.224, 0.225][c];
                        assert_eq!(actual.to_bits(), expected.to_bits());
                    }
                    assert_eq!(row[width..], [0., 0.]);
                }
            }
        }
    }

    #[test]
    fn detector_components_join_diagonals_preserve_edges_and_clear_scratch() {
        let mut map = [0.; 12 * 8];
        for y in 0..4 {
            map[y * 12..y * 12 + 4].fill(1.);
            map[y * 12 + 8..(y + 1) * 12].fill(1.);
        }
        map[4 * 12 + 4] = 1.;
        let (mut mask, mut queue, mut boxes) = (Vec::new(), Vec::new(), Vec::new());
        text_regions(&map, 12, 8, 12, 8, &mut mask, &mut queue, &mut boxes);
        assert_eq!(boxes, [RectI { x: 0, y: 0, w: 7, h: 7 }, RectI { x: 7, y: 0, w: 5, h: 5 }]);
        text_regions(&[0.5; 32], 4, 8, 4, 8, &mut mask, &mut queue, &mut boxes);
        assert!(boxes.is_empty());
    }

    #[test]
    fn avx2_decoder_keeps_first_maximum_and_checks_tail() {
        if std::is_x86_feature_detected!("avx2") {
            let mut scores = [-1.; 19];
            scores[0] = 3.;
            scores[7] = 3.;
            scores[16] = 3.;
            assert_eq!(unsafe { argmax_avx2(&scores) }, argmax_sse2(&scores));
            scores[18] = 4.;
            assert_eq!(unsafe { argmax_avx2(&scores) }, 18);
        }
    }

    #[test]
    fn ocr_leaves_compute_headroom_on_small_hosts() {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        println!("OCR intra-op threads={} on {cores} logical processors, inter-op threads=1", inference_threads(cores, true));
        for (cores, threads) in [(1, 1), (2, 1), (4, 1), (8, 2), (12, 3), (16, 4), (20, 4), (23, 4), (24, 8), (32, 8)] {
            assert_eq!(inference_threads(cores, true), threads);
            assert_eq!(inference_threads(cores, false), threads.min(4));
        }
    }
}
