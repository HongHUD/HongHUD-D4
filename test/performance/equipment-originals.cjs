'use strict';
// A single reviewed original set for the two hardware comparisons. Keep
// paths, raw client images and their history outside the distribution.
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const path = require('node:path');
const fs = require('node:fs');
const sha = data => createHash('sha256').update(data).digest('hex');
const hash = file => sha(fs.readFileSync(file));
const pins = require('../baselines/phase8-replay.json');
const gear = require('../baselines/phase4-affixes.json').originals;

module.exports = function originals(frames, sources) {
  assert.equal(frames.length, pins.sets.all.frames);
  assert.equal(sha(JSON.stringify(frames.map(({ path, ...item }) => item))), pins.sets.all.manifest);
  assert.equal(hash(sources), pins.sources);
  const registry = JSON.parse(fs.readFileSync(sources, 'utf8'));
  assert.equal(registry.length, frames.length);
  for (const key of ['id', 'raw', 'bgr']) {
    assert.equal(new Set(registry.map(r => r[key])).size, frames.length, 'Duplicate ' + key);
  }
  const byId = new Map(registry.map(r => [r.id, r]));
  // Reviewed card transitions in the Phase 8 direction manifest. The unresolved
  // transparency case is pinned separately in phase4-affixes. No derived labels.
  const excluded = new Set([
    '151', '650', '651', '652', '699', '1015', '1045', '1050', '1349', '1350', '1354', '1414',
    ...gear.filter(x => x.exclude).map(x => x.id),
  ]);
  const selected = new Set(gear.filter(x => !x.exclude).map(x => x.id));
  const stable = [], sample = [];
  for (const [i, { id, path: file, client }] of frames.entries()) {
    if (excluded.has(id)) continue;
    const ref = byId.get(id);
    assert.ok(id !== '861' && ref?.batch && path.isAbsolute(file), id);
    assert.ok(['client', 'identical', 'live', 'rgb', 'feedback'].includes(ref.method), id);
    assert.deepEqual(client, ref.client, id);
    assert.deepEqual(client.slice(0, 2), ref.offset, id);
    const [x, y, w, h] = client;
    assert.ok(x >= 0 && y >= 0 && w > 0 && h >= 1080 && x + w <= ref.shape[0] && y + h <= ref.shape[1], id);
    assert.equal(hash(file), ref.raw, id);
    const item = { id, path: file, client };
    stable.push(item);
    if (i % 37 === 0 || selected.has(id)) sample.push(item);
  }
  assert.equal(stable.length, 1783);
  assert.equal(new Set(stable.map(row => row.id)).size, stable.length);
  assert.equal(sample.length, 76);
  return {stable, sample};
};
