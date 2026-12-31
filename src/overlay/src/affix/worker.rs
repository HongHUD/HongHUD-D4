//! Sole owner of the OCR model. The scanner still validates the generation and
//! frame of each delivered result, including replies served from the cache.
use super::{
    finish_scan, scan_lines, talisman_card, AffixIssue, OcrResponse, ScanReply, ScanRequest,
    ScanTarget,
};
use crate::native_ocr::OcrWorker;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

pub(super) struct Worker {
    #[cfg(feature = "ocr-gpu")]
    pub(super) gpu_requested: Arc<std::sync::atomic::AtomicBool>,
    pub(super) jobs: Receiver<ScanRequest>,
    pub(super) results: Sender<ScanReply>,
    pub(super) signal: SyncSender<()>,
    pub(super) unavailable: Arc<OnceLock<AffixIssue>>,
    pub(super) generations: Arc<[AtomicU64; 2]>,
}

impl Worker {
    pub(super) fn spawn(self, data_dir: &Path, trace: bool) {
        let Self {
            jobs, results, signal, unavailable: worker_unavailable, generations: current,
            #[cfg(feature = "ocr-gpu")]
            gpu_requested,
        } = self;
        let assets = data_dir.join("assets/ocr");
        thread::spawn(move || {
            crate::background::lower_priority();
            let mut engine: Option<OcrWorker> = None;
            let mut prewarm_ms = None;
            for request in jobs {
                // Only this thread touches the engine, always between jobs.
                // A full queue can swallow the wake, never the release flag.
                #[cfg(feature = "ocr-gpu")]
                let requested = gpu_requested.load(Ordering::Acquire);
                #[cfg(feature = "ocr-gpu")]
                if !requested {
                    if let Some(worker) = engine.as_mut() {
                        worker.release_gpu();
                    }
                    prewarm_ms = None;
                }
                let started = match &request {
                    #[cfg(feature = "ocr-gpu")]
                    ScanRequest::ReleaseGpu => continue,
                    #[cfg(feature = "ocr-gpu")]
                    ScanRequest::Prepare if !requested => continue,
                    ScanRequest::Prepare => trace.then(Instant::now),
                    ScanRequest::Read(job, _) => job.timing.as_ref().map(|_| Instant::now()),
                };
                // A superseded global read can be the first command after
                // launch or a failed session. It still owes a reply, but it
                // need not load models just to discard them. Prepare stays
                // independent of any particular card generation.
                let stale = matches!(&request, ScanRequest::Read(job, _)
                    if job.generation != current[job.card].load(Ordering::Relaxed));
                #[cfg(feature = "ocr-gpu")]
                let stale = stale || (!requested && matches!(&request,
                    ScanRequest::Read(_, ScanTarget::Equipment(_) | ScanTarget::Global)));
                if engine.is_none() && !stale {
                    #[cfg(feature = "ocr-gpu")]
                    let loaded = if matches!(request, ScanRequest::Prepare)
                        || (cfg!(feature = "ocr-compute") && matches!(request,
                            ScanRequest::Read(_, ScanTarget::Equipment(_) | ScanTarget::Global)))
                    {
                        OcrWorker::start_preparing(&assets)
                    } else {
                        OcrWorker::start(&assets)
                    };
                    #[cfg(not(feature = "ocr-gpu"))]
                    let loaded = OcrWorker::start(&assets);
                    match loaded {
                        Ok(worker) => engine = Some(worker),
                        Err(_) => {
                            let _ = worker_unavailable.set(AffixIssue::OcrUnavailable);
                            break;
                        }
                    }
                }
                let ScanRequest::Read(job, mut target) = request else {
                    // A talisman may already have initialized the CPU reader.
                    // Explicit preparation still applies to that same worker.
                    #[cfg(feature = "ocr-gpu")]
                    if let Some(worker) = engine.as_mut() {
                        worker.prepare_gpu();
                    }
                    prewarm_ms = started.map(|at| at.elapsed().as_secs_f64() * 1000.0);
                    continue;
                };
                let opened = started.map(|_| Instant::now());

                let mut worker_timing = None;
                let mut fresh = None;
                let reuse = match &mut target {
                    ScanTarget::Equipment(lines) => lines.take(),
                    _ => None,
                };
                let reused = reuse.is_some();
                let mut read_complete = None;
                // Skip either queued card on a page change or a different
                // item. This is only a work-saving hint: the consumer still
                // validates both the generation and the actual pixels.
                let cancelled = || stale || job.generation != current[job.card].load(Ordering::Relaxed);
                let mut cancelled_at = None;
                let result = if cancelled() {
                    cancelled_at = Some("before_read");
                    crate::telemetry::count("card_cancel_before_read");
                    Ok(Ok(None))
                } else {
                    let _ocr = crate::telemetry::span("equipment_ocr");
                    let read = if let Some(lines) = reuse {
                        Ok(Some(OcrResponse { lines, timing: None }))
                    } else {
                        let worker = engine.as_mut().expect("active card has a model");
                        crate::telemetry::count(match target {
                            ScanTarget::Equipment(_) => "card_equipment_read",
                            ScanTarget::Global => "card_global_read",
                            ScanTarget::Talisman(..) => "card_talisman_read",
                        });
                        let measurement = crate::quality::begin_ocr();
                        let read = worker.read_cancellable(
                            job.crop, job.height, &job.pixels, !matches!(target, ScanTarget::Talisman(..)),
                            job.timing.is_some(), &cancelled,
                        );
                        if let Some(measurement) = measurement {
                            if !cancelled() && !matches!(read, Ok(None)) {
                                measurement.finish(read.is_ok());
                            }
                        }
                        if job.timing.is_some() && !matches!(&read, Ok(Some(_))) {
                            worker_timing = worker.take_partial_timing();
                        }
                        read
                    };
                    read.map(|mut response| {
                        read_complete = opened.map(|_| Instant::now());
                        if let Some(response) = response.as_mut() {
                            worker_timing = response.timing.take();
                        }
                        if cancelled() {
                            cancelled_at = Some("before_match");
                            crate::telemetry::count("card_cancel_before_match");
                            return Ok(None);
                        }
                        let _match = crate::telemetry::span("ocr_affix_match");
                        match &target {
                            // Global searches have no bag cell and cannot
                            // populate the focused inventory history.
                            ScanTarget::Global => finish_scan(&job, response),
                            ScanTarget::Equipment(_) => {
                                if !reused && job.card == 0 {
                                    fresh = response.as_ref().map(|r| (job.crop, r.lines.clone()));
                                }
                                finish_scan(&job, response)
                            }
                            ScanTarget::Talisman(plan, index) => scan_lines(&job, response)
                                .and_then(|lines| talisman_card::finish(&job, &lines, plan, *index)),
                        }
                    })
                };
                let outcome = match result {
                    Ok(outcome) => outcome,
                    Err(_) => {
                        // Retry model initialization on the next scan.
                        engine = None;
                        Err(AffixIssue::ReadFailed)
                    }
                };
                let finished = opened.map(|_| Instant::now());
                let timing = job.timing.as_ref().zip(started).zip(opened).zip(finished)
                    .map(|(((dispatch, started), opened), finished)| {
                        let elapsed = |span: Duration| span.as_secs_f64() * 1000.0;
                        let trace = serde_json::json!({
                            "event":"scan_done", "scan":dispatch.scan, "card":job.card,
                            "generation":job.generation, "attempt":dispatch.attempt,
                            "candidate_to_queue_ms":elapsed(dispatch.queued_at - dispatch.first_seen),
                            "preview":dispatch.preview, "cancelled_at":cancelled_at,
                            "source":match target {
                                ScanTarget::Equipment(_) => "equipment",
                                ScanTarget::Global => "global",
                                ScanTarget::Talisman(..) => "talisman",
                            },
                            "ready_ms":dispatch.hover_started.map(|start| elapsed(finished - start)),
                            "copy_ms":dispatch.copy_ms, "queue_ms":elapsed(started - dispatch.queued_at),
                            "startup_ms":elapsed(opened - started), "prewarm_ms":prewarm_ms.take(),
                            "queued_to_ready_ms":elapsed(finished - dispatch.queued_at),
                            "read_and_match_ms":elapsed(finished - opened),
                            "ocr_ms":read_complete.map(|at| elapsed(at - opened)),
                            "match_ms":read_complete.filter(|_| cancelled_at.is_none()).map(|at| elapsed(finished - at)),
                            "issue":match &outcome {
                                Ok(Some(result)) => result.issue.map(|issue| format!("{issue:?}")),
                                Err(issue) => Some(format!("{issue:?}")),
                                Ok(None) => None,
                            },
                            "ocr":worker_timing, "reused":reused,
                            "result":match &outcome {
                                Ok(Some(result)) if !result.views.is_empty() => "view",
                                Ok(Some(_)) => "header_only",
                                // A later generation change affects delivery, not work already done.
                                Ok(None) if cancelled_at.is_some() => "cancelled",
                                Ok(None) => "no_tooltip",
                                Err(_) => "error",
                            },
                            "rows":match &outcome {
                                Ok(Some(result)) => result.views.first().map(|view| {
                                    view.rows.iter().map(|r| [r.x, r.y]).collect::<Vec<_>>()
                                }),
                                _ => None,
                            },
                            "crop":[job.crop.x, job.crop.y, job.crop.w, job.crop.h],
                        });
                        (finished, trace)
                    });
                if results
                    .send(ScanReply {
                        fresh,
                        card: job.card,
                        generation: job.generation,
                        outcome,
                        pixels: job.pixels,
                        timing,
                    })
                    .is_err()
                {
                    break;
                }
                let _ = signal.try_send(());
            }
        });
    }
}
