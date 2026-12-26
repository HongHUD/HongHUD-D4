// Offline only. See docs/scene-live-capture.md. Never infer ground truth from a detector.
const fs = require('node:fs');
const path = require('node:path');
const { createHash } = require('node:crypto');
const assert = require('node:assert/strict');

const args = process.argv.slice(2);
const write = args[0] === '--write-manifest';
if (write) args.shift();
assert(args.length && args.every(s => !s.startsWith('-')), 'check.cjs [--write-manifest] <run> ...');

const unique = new Set();
let total = 0;
const hasAffix = e => Boolean(e?.show && e.guidance && e.views.some(Boolean));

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
  const manifest = [];
  const report = { run: path.basename(dir), masked: 0, leaks: [], gaps: [], changes: [], handoffs: [] };
  let observe = trackHandoffs(report);
  const text = fs.readFileSync(path.join(dir, 'events.jsonl'), 'utf8');
  assert(text.endsWith('\n'), 'Empty or incomplete event log');
  let prev, lastSubmit, start = -1;
  for (const line of text.trimEnd().split(/\r?\n/)) {
    const e = JSON.parse(line);
    assert(e.start >= start && e.grab >= e.start && e.detect >= e.grab && e.end >= e.detect,
      'Invalid event timestamps');
    if (e.submitted) assert(e.detect <= e.submitted[1] && e.submitted[1] <= e.end,
      'Submission outside event interval');
    start = e.start;
    assert(!e.dropped, 'Dropped frame at ' + start + ' us. Review the gap before using this run.');
    if (e.fresh) {
      const [w, h] = e.size;
      assert(Number.isSafeInteger(w) && Number.isSafeInteger(h) && w > 0 && h >= 1080);
      assert.equal(e.file, String(manifest.length + 1).padStart(5, '0') + '.bgra');
      assert(files.delete(e.file), 'Missing or repeated file ' + e.file);
      const file = path.join(dir, e.file);
      assert.equal(fs.statSync(file).size, w * h * 4, e.file);
      const sha256 = createHash('sha256').update(fs.readFileSync(file)).digest('hex');
      manifest.push({ file: e.file, client: e.size, start_us: start, source_us: e.source, sha256 });
      unique.add(sha256);
      if (e.input === 'Uncertain' || e.input === 'Xbox') {
        if (e.effective[0] === -1 && e.effective[1] === -1) report.masked++;
        else report.leaks.push(e.file);
      }
      // Flag long sampling gaps for manual review. Do not join observations across them.
      if (prev && start - prev.start > 500000) {
        report.gaps.push({ before: e.file, us: start - prev.start });
        prev = lastSubmit = undefined;
        observe = trackHandoffs(report);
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
    }
    observe(e, prev, lastSubmit);
    if (e.submitted?.[0]) lastSubmit = e;
  }
  assert(manifest.length && !files.size, 'Missing frames or unreferenced BGRA files');
  const index = path.join(dir, 'manifest.json');
  if (write) fs.writeFileSync(index, JSON.stringify(manifest, null, 1) + '\n', { flag: 'wx' });
  else assert.deepEqual(JSON.parse(fs.readFileSync(index, 'utf8')), manifest, 'Manifest mismatch in ' + dir);
  total += manifest.length;
  console.log(JSON.stringify({ ...report, frames: manifest.length }, null, 2));
}
console.log(JSON.stringify({ total, uniqueSha256: unique.size }));
