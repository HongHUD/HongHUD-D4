'use strict';
// Recompute paired timings without pooling unlike client sizes. Each file is
// an independent run. Repetitions are calls, not new images or votes.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const [kind, manifest, ...files] = process.argv.slice(2);
assert(['--order', '--snapshot'].includes(kind) && manifest && files.length,
  'Expected --order|--snapshot clients.json results.jsonl [...]');
const {inputs} = JSON.parse(fs.readFileSync(manifest, 'utf8'));
assert(Array.isArray(inputs) && inputs.length);
const ids = new Map();
for (const {id, client} of inputs) {
  assert(typeof id === 'string' && id && !ids.has(id), 'Missing or duplicate source');
  assert(Array.isArray(client) && client.length === 4 && client.every(Number.isSafeInteger));
  const [x, y, width, height] = client;
  assert(x >= 0 && y >= 0 && width > 0 && height >= 1080, 'Invalid client');
  ids.set(id, {width, bytes: 4 * width * height});
}
const snapshot = kind === '--snapshot';
const perArm = snapshot ? 100 : 200;
const fields = snapshot ? ['handoff_ns', 'total_ns'] : ['submit_ns', 'map_ns', 'copy_ns',
  'whispers_read_ns', 'detail_ns', 'vision_read_ns', 'refine_ns', 'total_ns'];
const time = n => Number.isFinite(n) && n >= 0;
function measure(values) {
  if (!values.length) return null;
  values.sort((a, b) => a - b);
  return [.50, .95].map(q => values[Math.ceil(values.length * q) - 1] / 1000);
}
function check(file) {
  const text = fs.readFileSync(file, 'utf8');
  assert(text.endsWith('\n'), 'Incomplete timing file');
  const groups = new Map();
  let control, timestamps, invalid = 0;
  for (const line of text.trimEnd().split(/\r?\n/)) {
    const r = JSON.parse(line), size = ids.get(r.id);
    assert(size && r.bytes === size.bytes, 'Input or byte count mismatch');
    const key = JSON.stringify(snapshot ? [r.id] : [r.id, r.srv, r.slot]);
    if (!groups.has(key)) groups.set(key, {id:r.id, srv:r.srv, slot:r.slot, A:[], B:[]});
    const g = groups.get(key);
    assert.equal(r.index, g.A.length + g.B.length, 'Missing or reordered observation');
    const b = [1, 2, 4, 7].includes(r.index % 8);
    assert(fields.every(k => time(r[k])), 'Missing duration');
    assert(r.total_ns >= fields.slice(0, -1).reduce((n, k) => n + r[k], 0));
    if (snapshot) {
      assert.equal(r.share, b);
    } else {
      assert([r.srv, r.slot, r.gpu_timing, r.control].every(x => typeof x === 'boolean'));
      control ??= r.control;
      timestamps ??= r.gpu_timing;
      assert.equal(r.control, control);
      assert.equal(r.gpu_timing, timestamps);
      assert.equal(r.arm, b ? 'B' : 'A');
      assert.equal(r.copy_first, b && !control);
      assert(Number.isSafeInteger(r.row_pitch) && r.row_pitch >= 4 * size.width);
      if (!timestamps) assert.equal(r.gpu_ns, null);
      else if (r.gpu_ns === null) invalid++;
      else {
        const {vision, whispers, bgra, total} = r.gpu_ns;
        assert([vision, whispers, bgra, total].every(time));
        assert(Math.abs(total - (vision + whispers + bgra)) < 1, 'Inconsistent GPU intervals');
      }
    }
    (b ? g.B : g.A).push(r);
  }
  assert.equal(groups.size, ids.size * (snapshot ? 1 : 4), 'Missing client or path');
  function timings(arm) {
    assert.equal(arm.length, perArm, 'Incomplete arm');
    const times = Object.fromEntries(fields.map(k => [k.slice(0, -3), measure(arm.map(r => r[k]))]));
    if (timestamps) {
      const valid = arm.filter(r => r.gpu_ns !== null);
      times.gpuSamples = valid.length;
      for (const k of ['vision', 'whispers', 'bgra', 'total']) times['gpu_' + k] = measure(valid.map(r => r.gpu_ns[k]));
    }
    return times;
  }
  const results = Array.from(groups.values(), ({id, srv, slot, A, B}) =>
    ({id, srv, slot, A: timings(A), B: timings(B)}));
  return {control, timestamps, invalid, perArm, results};
}
console.log(JSON.stringify({unit: 'microseconds', percentiles:[50, 95], runs:files.map(check)}, null, 2));
