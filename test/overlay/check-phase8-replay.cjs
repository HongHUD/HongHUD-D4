'use strict';
// Read-only comparison of reviewed real frames. See test/README.md and test/baselines/phase8-replay.json.
// node check-phase8-replay.cjs <manifest> <sources> <reference.jsonl> <replay.jsonl> [metadata.jsonl]
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {createHash} = require('node:crypto');
const pins = require('../baselines/phase8-replay.json');
const {checkGuideFields} = require('./replay-fields.cjs');
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const args = process.argv.slice(2);
assert(args.length === 4 || args.length === 5, 'Provide manifest, sources, reference, replay and optional WGC metadata');
const [manifest, sourceFile, beforeFile, afterFile, metadata] = args;
const read = file => fs.readFileSync(file, 'utf8').trim();
const lines = file => read(file).split(/\r?\n/).map(JSON.parse);
const inputs = JSON.parse(read(manifest));
// File locations can change. Pin the ordering, client bounds and assertions,
// then bind each relocated file to the reviewed raw-file digest below.
const digest = sha256(JSON.stringify(inputs.map(({path, ...row}) => row)));
const entry = Object.entries(pins.sets).find(([, pin]) => pin.manifest === digest);
assert(entry, 'Manifest does not match a reviewed Phase 8 input set');
const [batch, pin] = entry;
assert.equal(inputs.length, pin.frames);
assert.equal(sha256(fs.readFileSync(sourceFile)), pins.sources, 'Unreviewed source registry');
assert.equal(sha256(fs.readFileSync(beforeFile)), pin.reference, 'Wrong historical reference');
assert.equal(Boolean(metadata), Boolean(pin.metadata), 'Unexpected replay mode');
if (metadata) assert.equal(sha256(fs.readFileSync(metadata)), pin.metadata, 'Wrong recording');
assert.notEqual(fs.realpathSync(beforeFile), fs.realpathSync(afterFile), 'Expected a new replay output');
const sources = JSON.parse(read(sourceFile));
const registry = new Map(sources.map(item => [item.id, item]));
const before = lines(beforeFile), after = lines(afterFile);
const records = metadata && lines(metadata);
const seen = new Set();
const changes = {};
let steps = 0;
assert.equal(registry.size, sources.length, 'Repeated source id');
assert.equal(new Set(sources.map(s => s.raw)).size, sources.length, 'Repeated source bytes');
assert.equal(new Set(sources.map(s => s.bgr)).size, sources.length, 'Repeated input region');
assert(inputs.length && inputs.length === before.length && inputs.length === after.length, 'Incomplete replay');
if (!metadata) assert.equal(inputs.length, sources.length, 'Incomplete main manifest');
const first = records?.findIndex(r => r.file === path.basename(inputs[0].path));
if (metadata) assert(first >= 0 && first + inputs.length <= records.length, 'Recording does not cover input');

function withoutTiming(value) {
  if (Array.isArray(value)) return value.map(withoutTiming);
  if (!value || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value)
    .filter(([k]) => k !== 'us' && !k.endsWith('_us'))
    .map(([k, v]) => [k, withoutTiming(v)]));
}

for (const [n, item] of inputs.entries()) {
  const {id, client} = item;
  const source = registry.get(id);
  assert(source && !seen.has(id) && id !== '861', 'Unverified or repeated input ' + id);
  seen.add(id);
  assert(source.batch && ['client', 'identical', 'live', 'rgb', 'feedback'].includes(source.method), id);
  assert.deepEqual(client, source.client, id);
  assert.deepEqual(client.slice(0, 2), source.offset, id);
  const [x, y, w, h] = client;
  assert(x >= 0 && y >= 0 && w > 0 && h >= 1080 && x + w <= source.shape[0] && y + h <= source.shape[1], id);
  assert.equal(sha256(fs.readFileSync(item.path)), source.raw, id);
  const old = withoutTiming(before[n]), current = withoutTiming(after[n]);
  checkGuideFields(current, old);
  assert.equal(old.id, id);
  assert.equal(current.id, id);
  assert.deepEqual(current.size, [w, h], id);
  assert.ok(current.global && 'candidate' in current.global, 'Enable global card replay for ' + id);
  if (!metadata) {
    assert(!item.step && current.sequence === null, id);
    assert.deepEqual(current, old, id);
    continue;
  }
  const rec = records[first + n];
  assert.equal(fs.realpathSync(item.path), fs.realpathSync(path.join(path.dirname(metadata), 'frames', rec.file)), id);
  assert.deepEqual([rec.width, rec.height], source.shape, id);
  assert.deepEqual(client, inputs[0].client, id);
  assert.equal(rec.window_gen, records[first].window_gen, id);
  assert.equal(rec.frame_id, records[first].frame_id + n, id);
  if (n) assert(rec.timestamp_ms > records[first + n - 1].timestamp_ms, id);
  assert.equal(current.sequence.frame_id, rec.frame_id, id);
  assert.equal(current.sequence.timestamp_ms, rec.timestamp_ms, id);
  if (item.step) steps++;
  // Phase 5 did not emit the later panel diagnostics. Compare every earlier field.
  // Phase 7 denies craft access whenever the card detector was skipped.
  const prev = old.sequence;
  if (prev.can_craft && prev.card_policy === 'Skip') {
    changes[prev.mode] = (changes[prev.mode] || 0) + 1;
    old.sequence = {...prev, can_craft: false};
  }
  for (const key of Object.keys(old)) assert.deepEqual(current[key], old[key], id + ' ' + key);
}
console.log(JSON.stringify({batch, frames: seen.size, steps, blockedAfterSkip: changes}));
