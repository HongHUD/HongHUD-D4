// Offline only. See docs/scene-live-capture.md. Never infer ground truth from a detector.
const fs = require('node:fs');
const path = require('node:path');
const { createHash } = require('node:crypto');
const assert = require('node:assert/strict');
const { recording, checkReplay } = require('./check-replay.cjs');

const args = process.argv.slice(2);
if (args[0] === '--capture') {
  assert.equal(args.length, 2, 'check.cjs --capture <run>');
  console.log(JSON.stringify(checkCapture(args[1]), null, 2));
  return;
}
const option = args[0]?.startsWith('--') ? args.shift() : null;
const write = option === '--write-manifest';
const segments = option === '--segments' || option === '--replay';
assert((!option || write || segments) && args.length && args.every(s => s && !s.startsWith('-')) &&
  (!segments || args.length === (option === '--replay' ? 3 : 2)),
  'check.cjs [--write-manifest] <run> ... OR --segments <new-ranges.json> <run> ' +
  'OR --replay <fresh.jsonl> <polls.jsonl> <run> OR --capture <run>');
const replay = option === '--replay' ? args.splice(0, 2) : null;
const rangesFile = option === '--segments' ? args.shift() : null;

const unique = new Set();
let total = 0;
const hasAffix = e => Boolean(e?.show && e.guidance && e.views.some(Boolean));

// A capture-only run can cover an interruption, including ticks with F9 off.
// Never infer visible pixels or an unobserved recovery from the log.
function checkCapture(dir) {
  assert.deepEqual(fs.readdirSync(dir), ['capture.jsonl'], 'Expected only a capture event log');
  const text = fs.readFileSync(path.join(dir, 'capture.jsonl'), 'utf8');
  assert(text.endsWith('\n'), 'Empty or incomplete capture log');
  const report = { run: path.basename(dir), ticks: 0, grabs: 0, fresh: 0, notices: 0, moves: 0, changes: [] };
  let previous;
  for (const line of text.trimEnd().split(/\r?\n/)) {
    const e = JSON.parse(line);
    const at = ' at tick ' + ++report.ticks;
    assert.equal(e.seq, report.ticks, 'Missing or reordered event' + at);
    assert(!('file' in e) && !('pixels' in e) && !('dropped' in e), 'Unexpected image data' + at);
    assert(['start', 'end', 'surface'].every(k => Number.isSafeInteger(e[k]) && e[k] >= 0) &&
      e.start >= (previous?.end ?? 0) && e.end >= e.start && e.surface >= (previous?.surface ?? 0),
      'Invalid timestamps or surface' + at);
    assert(['requested', 'enabled', 'wgc', 'fresh', 'usable', 'guidance', 'cancelled', 'shown']
      .every(k => typeof e[k] === 'boolean'), 'Missing flags' + at);
    assert(!e.enabled || e.requested, 'Enabled against user preference' + at);
    assert(typeof e.state === 'string' || (e.state === null && e.cancelled), 'Invalid status' + at);
    assert(e.client === null || (Array.isArray(e.client) && e.client.length === 4 &&
      e.client.every(Number.isSafeInteger) && e.client[2] > 0 && e.client[3] > 0), 'Invalid client' + at);
    if (previous && previous.surface === e.surface) {
      assert.deepEqual(previous.client?.slice(2), e.client?.slice(2), 'Changed size on same surface' + at);
      if (e.client && e.client.slice(0, 2).some((v, i) => previous.client[i] !== v)) report.moves++;
    }
    assert([null, 'NewFrame', 'Unchanged', 'Error', 'InvalidFrame'].includes(e.capture) &&
      e.fresh === (e.capture === 'NewFrame') && (!e.fresh || e.usable) &&
      (e.source === null || (e.fresh && Number.isSafeInteger(e.source))), 'Invalid capture' + at);
    assert(e.submitted === null || (Array.isArray(e.submitted) && e.submitted.length === 2 &&
      typeof e.submitted[0] === 'boolean' && Number.isSafeInteger(e.submitted[1]) &&
      e.submitted[1] >= e.start && e.submitted[1] <= e.end), 'Invalid submission' + at);
    if (e.cancelled) assert(e.submitted?.[0] === false && !e.shown, 'Cancelled but published' + at);
    if (e.submitted?.[0]) assert(e.shown && e.enabled, 'Unexpected submission' + at);
    const low = Boolean(e.client && e.client[3] < 1080);
    assert.equal(e.state === 'resolution_too_low', low, 'Height gate mismatch' + at);
    if (!e.client || low) {
      assert.equal(e.state, low ? 'resolution_too_low' : 'waiting_game', 'Unexpected pause' + at);
      assert(!e.wgc && e.capture === null && !e.usable && !e.guidance, 'Active while paused' + at);
      if (low && e.submitted?.[0]) report.notices++;
    }
    if (e.capture === 'Error' || e.capture === 'InvalidFrame') assert(!e.usable, 'Stale frame' + at);
    if (e.usable) assert(e.wgc, 'Cached frame without a source' + at);
    if (previous && (!previous.usable || previous.surface !== e.surface) && e.usable) {
      assert(e.fresh, 'Resumed without a fresh frame' + at);
    }
    if (!e.enabled || !e.usable) {
      assert(!e.guidance && (!e.shown || (low && e.enabled)), 'Old guidance not hidden' + at);
    }
    if (e.capture !== null) report.grabs++;
    if (e.fresh) report.fresh++;
    if (!previous || ['surface', 'requested', 'enabled', 'wgc', 'usable', 'guidance', 'shown', 'state']
      .some(k => e[k] !== previous[k]) || e.cancelled ||
      (['Error', 'InvalidFrame'].includes(e.capture) && previous.capture !== e.capture)) {
      report.changes.push(e);
    }
    previous = e;
  }
  return report;
}

// Track only confirmed, same-page layout changes. An intermediate unknown
// marks the first departure. A successful redraw can occur on a worker poll
// without a fresh game frame. Neither timestamp denotes monitor presentation.
function trackHandoffs(report) {
  let layout, departure, active;
  return (event, frame, previousSubmit) => {
    if (!frame || event.pending || event.input === 'Outside' ||
        (layout && layout.scene !== event.scene)) {
      layout = departure = active = undefined;
    }
    if (!frame || event.pending || event.input === 'Outside') return;
    if (event.fresh) {
      if (layout && layout.input !== event.input) {
        active = undefined;
        departure ??= { event, previousSubmit };
      }
      if (event.input === 'Uncertain') return;
      if (layout && layout.input !== event.input) {
        const first = departure.event;
        const row = {
          from: layout.input, to: event.input, scene: event.scene,
          first: first.file, confirmed: event.file,
          previousAffix: departure.previousSubmit ? hasAffix(departure.previousSubmit) : null,
          clearUs: first.submitted?.[0] && !first.views.some(Boolean)
            ? first.submitted[1] - first.detect : null,
          nextAffixUs: null, nextAffixFrame: null
        };
        report.handoffs.push(row);
        active = { row, detect: first.detect };
      }
      layout = event;
      departure = undefined;
    }
    if (active && active.row.to === event.input && event.submitted?.[0] && hasAffix(event)) {
      active.row.nextAffixUs = event.submitted[1] - active.detect;
      active.row.nextAffixFrame = frame.file;
      active = undefined;
    }
  };
}

for (const dir of args) {
  const entries = fs.readdirSync(dir);
  assert(!entries.some(name => name.endsWith('.error')), 'Writer error in ' + dir);
  const files = new Set(entries.filter(name => name.endsWith('.bgra')));
  const index = path.join(dir, 'manifest.json');
  // Never rewrite the original manifest or infer any missing frame. The
  // ordinary whole-run check still requires every single original file.
  const original = write ? null : JSON.parse(fs.readFileSync(index, 'utf8'));
  if (!write) assert(Array.isArray(original), 'Expected an original manifest');
  const ranges = [];
  let ordinal = 0;
  const manifest = [];
  const report = { run: path.basename(dir), masked: 0, leaks: [], gaps: [], changes: [], handoffs: [] };
  const checkEvent = recording();
  const retained = [];
  let observe = trackHandoffs(report);
  const text = fs.readFileSync(path.join(dir, 'events.jsonl'), 'utf8');
  assert(text.endsWith('\n'), 'Empty or incomplete event log');
  let prev, lastSubmit, start = -1;
  for (const line of text.trimEnd().split(/\r?\n/)) {
    const e = JSON.parse(line);
    checkEvent(e);
    assert(e.start >= start && e.grab >= e.start && e.detect >= e.grab && e.end >= e.detect,
      'Invalid event timestamps');
    assert(e.submitted === null || (Array.isArray(e.submitted) && e.submitted.length === 2 &&
      typeof e.submitted[0] === 'boolean' && Number.isSafeInteger(e.submitted[1]) &&
      e.detect <= e.submitted[1] && e.submitted[1] <= e.end), 'Invalid submission or timestamp');
    start = e.start;
    assert(!e.dropped, 'Dropped frame at ' + start + ' us. Review the gap before using this run.');
    if (e.fresh) {
      const [w, h] = e.size;
      assert(Number.isSafeInteger(w) && Number.isSafeInteger(h) && w > 0 && h >= 1080);
      ordinal++;
      assert.equal(e.file, String(ordinal).padStart(5, '0') + '.bgra');
      const metadata = { file: e.file, client: e.size, start_us: start, source_us: e.source };
      if (segments) {
        const record = original[ordinal - 1];
        assert(record && /^[0-9a-f]{64}$/.test(record.sha256), 'Missing digest for ' + e.file);
        assert.deepEqual(record, { ...metadata, sha256: record.sha256 }, 'Metadata mismatch for ' + e.file);
        if (!files.has(e.file)) {
          prev = lastSubmit = undefined;
          observe = trackHandoffs(report);
          continue;
        }
      }
      assert(files.delete(e.file), 'Missing or repeated file ' + e.file);
      const file = path.join(dir, e.file);
      assert.equal(fs.statSync(file).size, w * h * 4, e.file);
      const sha256 = createHash('sha256').update(fs.readFileSync(file)).digest('hex');
      if (segments) assert.equal(sha256, original[ordinal - 1].sha256, 'Digest mismatch for ' + e.file);
      manifest.push({ ...metadata, sha256 });
      unique.add(sha256);
      if (e.input === 'Uncertain' || e.input === 'Xbox') {
        if (e.effective[0] === -1 && e.effective[1] === -1) report.masked++;
        else report.leaks.push(e.file);
      }
      // Flag long sampling gaps for manual review. Do not join observations across them.
      if (prev && (start - prev.start > 500000 ||
          (segments && (prev.size[0] !== w || prev.size[1] !== h)))) {
        report.gaps.push({ before: e.file, us: start - prev.start });
        prev = lastSubmit = undefined;
        observe = trackHandoffs(report);
      }
      if (segments) {
        if (!prev) ranges.push([ordinal, ordinal]);
        else ranges.at(-1)[1] = ordinal;
      }
      if (prev && (prev.scene !== e.scene || prev.input !== e.input)) {
        report.changes.push({
          file: e.file, scene: e.scene, input: e.input,
          previousAffix: lastSubmit?.views.some(Boolean) ?? null,
          submittedAffix: e.submitted?.[0] ? e.views.some(Boolean) : null,
          detectToSubmitUs: e.submitted?.[0] ? e.submitted[1] - e.detect : null
        });
      }
      prev = e;
    } else {
      assert(!e.file, 'File attached to a non-fresh event');
      if (segments && (!prev || start - prev.start > 500000)) continue;
    }
    if (replay) retained.push({ event: e, ordinal, first: ranges.at(-1)[0] });
    observe(e, prev, lastSubmit);
    if (e.submitted?.[0]) lastSubmit = e;
  }
  assert(manifest.length && !files.size, 'Missing frames or unreferenced BGRA files');
  if (segments) {
    assert.equal(ordinal, original.length, 'Incomplete events.jsonl');
    report.segments = ranges.length;
    report.missing = ordinal - manifest.length;
    if (replay) {
      report.replay = checkReplay(retained, ...replay);
      report.uniqueSha256 = unique.size;
    } else fs.writeFileSync(rangesFile, JSON.stringify(ranges) + '\n', { flag: 'wx' });
  } else if (write) fs.writeFileSync(index, JSON.stringify(manifest, null, 1) + '\n', { flag: 'wx' });
  else assert.deepEqual(original, manifest, 'Manifest mismatch in ' + dir);
  total += manifest.length;
  console.log(JSON.stringify({ ...report, frames: manifest.length }, null, 2));
}
if (!replay) console.log(JSON.stringify({ total, uniqueSha256: unique.size }));
