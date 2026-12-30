'use strict';
// Select real inputs from a pinned replay or summarize the resulting A/B and
// A/A files. No output from a detector supplies an expected scene or label.
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const pins = require('../baselines/phase8-replay.json');
const lines = file => fs.readFileSync(file, 'utf8').trim().split(/\r?\n/).map(JSON.parse);
const sha = data => createHash('sha256').update(data).digest('hex');
const [mode, manifest, sources, probes, ...outputs] = process.argv.slice(2);
assert.ok((mode === '--prepare' && outputs.length === 1) ||
  (mode === '--compare' && outputs.length === 2), 'See test/performance/frame-demand.md');
const inputs = JSON.parse(fs.readFileSync(manifest, 'utf8'));
assert.equal(sha(JSON.stringify(inputs.map(({path, ...item}) => item))), pins.sets.all.manifest);
assert.equal(sha(fs.readFileSync(sources)), pins.sources);
const registry = new Map(JSON.parse(fs.readFileSync(sources)).map(row => [row.id, row]));
const observations = lines(probes);
assert.equal(inputs.length, observations.length);
const counts = {excluded: 0, retained: 0, extra: 0};
const selection = inputs.filter(({id, path, client}, i) => {
  const item = registry.get(id);
  assert.ok(item?.batch && client[3] >= 1080);
  assert.deepEqual(client, item.client);
  const row = observations[i];
  assert.equal(row.id, id);
  assert.equal(typeof row.global, 'boolean');
  assert.ok(['possible', 'absent'].includes(row.probe));
  if (row.global) assert.equal(row.probe, 'possible', 'Missed CPU candidate ' + id);
  counts[row.global ? 'retained' : row.probe === 'absent' ? 'excluded' : 'extra']++;
  const take = i % 37 === 0 || ['CharacterSelection', 'Disconnected'].includes(row.observed)
    || (row.global && !['Equipment', 'Talisman'].includes(row.observed));
  if (take) assert.equal(sha(fs.readFileSync(path)), item.raw, 'Changed original ' + id);
  return take;
});
console.log({inputs: inputs.length, ...counts, selected: selection.length});
if (mode === '--prepare') {
  fs.writeFileSync(outputs[0], JSON.stringify(selection), {flag: 'wx'});
  process.exit(0);
}
function median(list) {
  const sorted = list.toSorted((a, b) => a - b);
  const mid = sorted.length >> 1;
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}
const [trial, control] = outputs.map(lines);
assert.equal(trial.length, selection.length * 2 * 24);
assert.equal(control.length, trial.length);
const groups = new Map();
let n = 0;
for (const {id, client: [, , w, h]} of selection) {
  for (const srv of [true, false]) {
    const timings = [[], [], [], []];
    const first = trial[n];
    const terminal = ['Disconnected', 'CharacterSelection'].includes(first.scene);
    let route;
    for (let index = 0; index < 24; index++, n++) {
      const arm = [1, 2, 4, 7].includes((index + 4) % 8);
      for (const [isControl, rows] of [[false, trial], [true, control]]) {
        const row = rows[n];
        assert.deepEqual([row.id, row.srv, row.arm_b, row.control, row.index, row.scene, row.candidate],
          [id, srv, arm, isControl, index, first.scene, first.candidate]);
        assert.ok(Number.isSafeInteger(row.host_ns) && row.host_ns > 0);
        const optimized = arm && !isControl;
        if (optimized && terminal) {
          if (row.scene === 'Disconnected') assert.equal(row.bytes, 0);
          else assert.ok(row.bytes > 0 && row.bytes < w * h * 4);
        } else assert.equal(row.bytes, w * h * 4);
        if (optimized && !terminal) {
          assert.ok(['possible', 'absent'].includes(row.probe));
          if (row.candidate) assert.equal(row.probe, 'possible');
        } else assert.equal(row.probe, 'unavailable');
        if (optimized) {
          const current = terminal ? row.scene : row.probe;
          route ??= current;
          assert.equal(current, route);
        }
        timings[2 * Number(isControl) + Number(arm)].push(row.host_ns / 1e6);
      }
    }
    const [a, b, c, d] = timings.map(median);
    const key = (srv ? 'direct/' : 'copy/') + route;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push([a, b, b - a, d - c]);
  }
}
for (const [path, group] of groups) {
  const [before, after, delta, noise] = [0, 1, 2, 3].map(i =>
    +median(group.map(sample => sample[i])).toFixed(4));
  console.log(JSON.stringify({path, count: group.length, before, after, delta, noise, unit: 'ms'}));
}
