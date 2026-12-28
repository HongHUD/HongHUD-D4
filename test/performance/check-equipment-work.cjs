// Run after checking the source manifest / replay with the existing validators.
// node test/performance/check-equipment-work.cjs --static results.jsonl
// node test/performance/check-equipment-work.cjs --replay fresh.jsonl polls.jsonl work.jsonl
// D4_REAL_OCR_TRACE=1 adds per-region model counts. D4_SLOT_WORK is the
// sidecar path for slot_probe::demand. Never equate a reply to a presentation.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const rows = file => fs.readFileSync(file, 'utf8').split(/\r?\n/).filter(Boolean).map(JSON.parse);
const count = n => Number.isSafeInteger(n) && n >= 0;
const time = n => Number.isFinite(n) && n >= 0;
const stats = a => {
  const ordered = a.filter(time).sort((x, y) => x - y);
  const at = p => ordered[Math.ceil(p * ordered.length) - 1] ?? null;
  return { n: ordered.length, p50: at(.5), p95: at(.95) };
};

// Input batches include recognizer padding. The three extra passes are
// subsets of the ORT totals and must not be added to them a second time.
function models(traces) {
  const work = { detections: 0, recognitionBatches: 0, recognitionRows: 0, fullFallbacks: 0,
    fallbackBatches: 0, lossSignBatches: 0, multiplierBatches: 0, detectionUs: 0, recognitionUs: 0,
    fallbackDetectionUs: 0, fallbackRecognitionUs: 0, lossSignUs: 0, multiplierUs: 0 };
  for (const trace of traces) {
    const m = trace.model;
    for (const field of ['detector_runs', 'fallback_batches', 'loss_sign_batches', 'multiplier_batches',
      'detection_us', 'recognition_us', 'fallback_detection_us', 'fallback_recognition_us',
      'loss_sign_us', 'multiplier_us', 'sampling_us', 'decoding_us']) assert(count(m[field]), field);
    assert(m.detector_runs <= 2 && trace.full_fallback === (m.detector_runs === 2));
    assert(Array.isArray(m.batches) && m.batches.every(b => Array.isArray(b) && b.length === 2 &&
      b.every(n => count(n) && n > 0)), 'Invalid recognition batch');
    assert(m.detector_runs || (!m.detection_us && !m.batches.length));
    assert(trace.full_fallback || (!m.fallback_batches && !m.fallback_detection_us && !m.fallback_recognition_us));
    assert(m.fallback_batches + m.loss_sign_batches + m.multiplier_batches <= m.batches.length);
    assert(m.fallback_detection_us <= m.detection_us);
    assert(m.fallback_recognition_us + m.loss_sign_us + m.multiplier_us <= m.recognition_us);
    work.detections += m.detector_runs;
    work.recognitionBatches += m.batches.length;
    work.recognitionRows += m.batches.reduce((sum, [n]) => sum + n, 0);
    work.fullFallbacks += Number(trace.full_fallback);
    work.fallbackBatches += m.fallback_batches;
    work.lossSignBatches += m.loss_sign_batches;
    work.multiplierBatches += m.multiplier_batches;
    work.detectionUs += m.detection_us;
    work.recognitionUs += m.recognition_us;
    work.fallbackDetectionUs += m.fallback_detection_us;
    work.fallbackRecognitionUs += m.fallback_recognition_us;
    work.lossSignUs += m.loss_sign_us;
    work.multiplierUs += m.multiplier_us;
  }
  return work;
}

function original(frames) {
  const cards = frames.flatMap(f => f.equipment);
  assert(cards.length && cards.every(c => c?.ocr_trace?.model.detector_runs && time(c.read_us)),
    'Expected D4_REAL_OCR and D4_REAL_OCR_TRACE=1');
  return { frames: frames.length, regions: cards.length, readUs: stats(cards.map(c => c.read_us)),
    comparisonUs: stats(cards.map(c => c.comparison_us)), work: models(cards.map(c => c.ocr_trace)) };
}

function replay(fresh, polls, events) {
  const ticks = [...fresh, ...polls].sort((a, b) => a.ordinal - b.ordinal ||
    a.start_us - b.start_us || Number(b.fresh) - Number(a.fresh));
  assert(fresh.length && fresh.every(r => r.fresh) && polls.every(r => !r.fresh));
  const outstanding = [], replies = [], groups = new Map();
  let segment, prev, i = 0, dispatched = 0, reuseSent = 0;
  for (const t of ticks) {
    if (t.segment_start !== segment) {
      assert(t.fresh && t.ordinal === t.segment_start && (segment == null || t.segment_start > segment));
      segment = t.segment_start;
      prev = null;
    }
    const before = prev?.cache;
    const delta = k => t.cache[k] - (before?.[k] ?? 0);
    const scans = t.scans - (prev?.scans ?? 0);
    const completed = delta('applied_replies') + delta('rejected_replies') + delta('expired_replies');
    prev = t;
    assert(count(scans) && scans <= 1 && (!scans || t.fresh), 'Dispatch without a new frame');
    assert(count(delta('reuse_sent')) && delta('reuse_sent') <= scans, 'Reuse without dispatch');
    if (!scans && !completed) continue;
    const e = events[i++];
    assert(e && ['start_us', 'segment_start', 'ordinal', 'fresh', 'input'].every(k => e[k] === t[k]),
      'Missing or reordered work event');
    assert.equal(e.dispatched, scans ? t.scans : null);
    assert.equal(e.replies.length, completed);
    assert.equal(e.replies.filter(r => r.changed).length, delta('applied_replies'));
    assert.equal(e.replies.filter(r => !r.current_generation).length, delta('expired_replies'));
    assert.equal(e.replies.filter(r => r.reuse_confirmed === false).length, delta('reuse_rejected'));
    assert.equal(e.replies.filter(r => r.reuse_applied).length, delta('reuse_applied'));
    for (const r of e.replies) {
      const n = outstanding.findIndex(s => s.segment === segment && s.scan === r.scan);
      assert(n >= 0, 'Reply without an outstanding dispatch in the same segment');
      const [sent] = outstanding.splice(n, 1);
      assert(r.event === 'scan_done' && (r.card === 0 || r.card === 1) && r.generation === sent.generations[r.card]);
      assert(r.reused === sent.reused && (!r.reused || !r.ocr));
      assert([null, 'before_read', 'before_match'].includes(r.cancelled_at));
      assert.equal(r.result === 'cancelled', r.cancelled_at !== null, 'Inconsistent cancellation stage');
      if (r.cancelled_at !== null) {
        assert(!r.changed && !r.current_generation && r.match_ms === null, 'Cancelled work was matched or applied');
        assert.equal(r.ocr_ms === null, r.cancelled_at === 'before_read', 'Unexpected partial read timing');
      }
      if (!r.reused && r.cancelled_at !== 'before_read') assert(r.ocr?.model, 'Missing measured inference');
      if (r.cancelled_at === 'before_read') assert(!r.ocr, 'Inference on cancelled request');
      assert(!r.reuse_applied || (r.reuse_confirmed === true && r.changed && r.reused));
      assert(!r.changed || (r.current_generation && r.result !== 'cancelled'));
      assert(time(r.queued_to_ready_ms) && time(r.receive_ms) && time(r.validation_ms));
      assert(Math.abs(r.receive_ms + r.validation_ms - r.result_delivery_ms) < .001);
      assert(Math.abs(r.queue_ms + r.startup_ms + r.read_and_match_ms - r.queued_to_ready_ms) < .001);
      const key = [r.source, sent.input, r.card ? 'equipped' : 'focus'].join('/');
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push(r);
      replies.push(r);
    }
    if (scans) {
      dispatched++;
      reuseSent += delta('reuse_sent');
      outstanding.push({ segment, scan: t.scans, input: t.input, generations: t.generations,
        reused: delta('reuse_sent') === 1 });
    }
  }
  assert.equal(i, events.length, 'Unreferenced work events');
  const summarize = a => ({ replies: a.length, applied: a.filter(r => r.changed).length,
    expired: a.filter(r => !r.current_generation).length,
    rejected: a.filter(r => r.current_generation && !r.changed).length,
    cancelledBeforeRead: a.filter(r => r.cancelled_at === 'before_read').length,
    cancelledBeforeMatch: a.filter(r => r.cancelled_at === 'before_match').length,
    reuseRejected: a.filter(r => r.reuse_confirmed === false).length,
    reuseApplied: a.filter(r => r.reuse_applied).length,
    retry: a.filter(r => r.attempt > 1).length,
    queueMs: stats(a.map(r => r.queue_ms)), candidateToQueueMs: stats(a.map(r => r.candidate_to_queue_ms)),
    queuedToReadyMs: stats(a.map(r => r.queued_to_ready_ms)), validationMs: stats(a.map(r => r.validation_ms)),
    expiredModelUs: a.filter(r => !r.current_generation && r.ocr).reduce((t, r) =>
      t + r.ocr.model.detection_us + r.ocr.model.recognition_us, 0),
    work: models(a.flatMap(r => r.ocr ? [r.ocr] : [])) });
  // At a recording boundary the worker can still be busy. Such requests
  // lack an observable reply and are neither cancellations nor timeouts.
  return { dispatched, reuseSent, unobserved: outstanding.length, ...summarize(replies),
    groups: Object.fromEntries(Array.from(groups, ([k, v]) => [k, summarize(v)])) };
}

const [mode, ...files] = process.argv.slice(2);
assert((mode === '--static' && files.length === 1) || (mode === '--replay' && files.length === 3),
  'Expected --static results.jsonl or --replay fresh.jsonl polls.jsonl work.jsonl');
const result = (mode === '--static' ? original : replay)(...files.map(rows));
console.log(JSON.stringify(result, null, 2));
