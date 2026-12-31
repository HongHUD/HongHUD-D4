'use strict';
// Run only the opted-in D3D11 prefilter on a reviewed set of unchanged
// originals. Keep all paths, per-image records and profiles outside the tree.
const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const {checkGuideFields} = require('../overlay/replay-fields.cjs');

const [manifest, sources, output, mode, ...args] = process.argv.slice(2);
const timing = args.at(-1) === '--measure';
if (timing) args.pop();
const audit = mode === '--audit';
assert.ok(audit ? !args.length : mode === '--run' && args.length === 2,
  'See test/performance/frame-demand.md');
const root = path.resolve(__dirname, '../..');
const dir = path.resolve(output);
const json = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const lines = file => fs.readFileSync(file, 'utf8').trim().split(/\r?\n/).map(JSON.parse);
const sha = data => createHash('sha256').update(data).digest('hex');
const hash = file => sha(fs.readFileSync(file));
const save = (file, obj) => {
  if (audit) assert.deepEqual(json(file), obj, file);
  else fs.writeFileSync(file, JSON.stringify(obj, null, 2) + '\n', { flag: 'wx' });
};
const {stable, sample} = require('./equipment-originals.cjs')(json(manifest), sources);
if (!audit) fs.mkdirSync(dir);
save(path.join(dir, 'stable.json'), stable);
if (timing) save(path.join(dir, 'sample.json'), sample);
const binaries = path.join(dir, 'binaries.json');
// The original two-hash array represents an archived old-vs-old run. Keep
// its full comparison intact. New runs always require guide-only output.
if (!audit) save(binaries, {version: 2, sha256: args.map(hash)});
const record = json(binaries);
const legacy = audit && Array.isArray(record);
if (!legacy) assert.equal(record.version, 2);
const runners = legacy ? record : record.sha256;
assert.ok(Array.isArray(runners) && runners.length === 2 && runners.every(v => /^[a-f0-9]{64}$/.test(v)) && runners[0] !== runners[1]);
const clean = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^D4_/i.test(k)));
function run(label, which, clock = false) {
  const folder = path.join(dir, label);
  const log = path.join(folder, 'process.log');
  if (!audit) {
    fs.mkdirSync(folder);
    const env = { ...clean, D4_REAL_FRAMES: path.join(dir, clock ? 'sample.json' : 'stable.json') };
    if (clock) env.D4_PIPELINE_RESULTS = path.join(folder, 'timings.jsonl');
    else Object.assign(env, {
      D4_REAL_RESULTS: path.join(folder, 'results.jsonl'),
      D4_REAL_COMPARE_CPU: '1', D4_REAL_GLOBAL: '1',
      D4_REAL_CARD_PROBE: path.join(folder, 'probes.jsonl'),
      ...(which === 1 ? { D4_REAL_CARD_VERIFY: '1' } : {}),
      D4_HELLWYRM_ATLAS: path.join(root, 'data/hellwyrm'),
    });
    const test = clock ? 'pipeline::demand::card_clock' : 'real_frames::replay';
    const exe = path.resolve(args[which]);
    assert.equal(hash(exe), runners[which]);
    const result = spawnSync(exe, ['--ignored', '--exact', 'capture::vision::tests::' + test,
      '--test-threads=1', '--nocapture'], { cwd: path.join(root, 'src/overlay'), env, windowsHide: true,
      timeout: 600000, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 });
    if (result.error) throw result.error;
    fs.writeFileSync(log, result.stdout + '\n' + result.stderr, { flag: 'wx' });
    assert.equal(result.status, 0, 'Replay failed, see ' + log);
  }
  const text = fs.readFileSync(log, 'utf8');
  assert.match(text, /test result: ok\. 1 passed; 0 failed/);
  if (clock) return lines(path.join(folder, 'timings.jsonl'));
  return { probes: lines(path.join(folder, 'probes.jsonl')), rows: lines(path.join(folder, 'results.jsonl')),
    checks: text.split(/\r?\n/).filter(s => s.startsWith('sample-check ')) };
}
const durations = new Set(['wall_us', 'cpu_us', 'us']);
const normalize = value => JSON.parse(JSON.stringify(value, (k, v) => durations.has(k) ? undefined : v));
const old = run('before', 0), current = run('after', 1);
const stats = { originals: stable.length, retained: 0, extra: 0, absent: 0,
  dark: 0, edges: 0, columns: 0, spans: 0 };
for (const r of [old, current]) {
  assert.equal(r.probes.length, stable.length);
  assert.equal(r.rows.length, stable.length);
}
assert.equal(current.checks.length, stable.length, 'Missing GPU scratch verification');
for (const [i, { id, client: [, , w, h] }] of stable.entries()) {
  const row = current.rows[i], probe = current.probes[i];
  assert.equal(row.id, id);
  assert.equal(probe.id, id);
  assert.deepEqual(row.size, [w, h]);
  const reference = normalize(old.rows[i]);
  if (!legacy) checkGuideFields(row, reference);
  assert.deepEqual(normalize(row), reference, id);
  assert.deepEqual(normalize(probe), normalize(old.probes[i]), id);
  assert.equal(typeof probe.global, 'boolean');
  assert.equal(row.global.candidate, probe.global);
  assert.ok(['possible', 'absent'].includes(probe.probe));
  if (probe.global) assert.equal(probe.probe, 'possible', 'Lost CPU candidate ' + id);
  stats[probe.global ? 'retained' : probe.probe === 'absent' ? 'absent' : 'extra']++;
  const check = current.checks[i].split(' ');
  const cols = Math.floor(w * 384 / h);
  assert.equal(check.length, 5);
  assert.deepEqual(check.slice(1, 4), [id, String(cols), String(cols - 2)]);
  const spans = Number(check[4]);
  assert.ok(Number.isSafeInteger(spans) && spans >= 0 && spans <= 8 * (cols - 2));
  stats.dark += cols * 384;
  stats.edges += (cols - 2) * 384;
  stats.columns += cols - 2;
  stats.spans += spans;
}
console.log(stats);
save(path.join(dir, 'counts.json'), stats);
if (timing) {
  const median = list => {
    const a = list.toSorted((x, y) => x - y);
    return (a[(a.length - 1) >> 1] + a[a.length >> 1]) / 2;
  };
  const reference = new Map(current.probes.map(row => [row.id, row]));
  const byImage = new Map();
  for (const [index, which] of [0, 1, 1, 0].entries()) {
    const rows = run('clock-' + index, which, true);
    assert.equal(rows.length, sample.length * 2 * 20);
    let n = 0;
    for (const { id } of sample) {
      for (const direct of [true, false]) {
        const timings = [[], [], [], []];
        for (let i = 0; i < 20; i++) {
          const r = rows[n++];
          assert.deepEqual([r.id, r.direct, r.i, r.probe, r.global],
            [id, direct, i, reference.get(id).probe, reference.get(id).global]);
          assert.ok(r.stage_ns.length === 4 && r.stage_ns.every(t => Number.isFinite(t) && t > 0));
          assert.ok(Math.abs(r.stage_ns.slice(0, 3).reduce((a, b) => a + b) - r.stage_ns[3]) < 0.01);
          r.stage_ns.forEach((t, j) => timings[j].push(t));
        }
        const key = id + '/' + direct;
        if (!byImage.has(key)) byImage.set(key, [[], []]);
        byImage.get(key)[which].push(timings.map(median));
      }
    }
  }
  const groups = [...byImage.values()].map(pair => pair.map(runs =>
    runs[0].map((_, j) => median(runs.map(r => r[j])) / 1000)));
  const summary = { sample: sample.length, paths: groups.length, unit: 'us',
    faster: groups.filter(([a, b]) => b[3] < a[3]).length,
    pairedMedianSaved: median(groups.map(([a, b]) => a[3] - b[3])), stages: {} };
  for (const [i, key] of ['sample', 'rails', 'pairs', 'total'].entries()) {
    summary.stages[key] = [0, 1].map(k => {
      const values = groups.map(pair => pair[k][i]).toSorted((a, b) => a - b);
      return { p50: median(values), p95: values[Math.ceil(values.length * .95) - 1] };
    });
  }
  console.log(JSON.stringify(summary, null, 2));
  save(path.join(dir, 'timings.json'), summary);
}
