'use strict';
// Check local originals first. Summaries weight every original once, even
// when a single frame exercises multiple selections or repeated GPU calls.
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const {isAbsolute} = require('node:path');

const [manifest, result] = process.argv.slice(2);
assert(manifest, 'Expected inputs.json [results.jsonl]');
const inputs = JSON.parse(fs.readFileSync(manifest, 'utf8'));
assert(Array.isArray(inputs) && inputs.length);
const seen = new Set(), ids = new Set();
for (const {id, path, digest, client, guide, scene, check_tree, tree_lock, step} of inputs) {
  assert(typeof id === 'string' && id && !ids.has(id), 'Invalid source id');
  assert(isAbsolute(path) && isAbsolute(guide) && step === undefined, id);
  if (check_tree === true) {
    assert(!scene || ['SkillTree(Fullscreen)', 'SkillTree(Panel)'].includes(scene), id);
    assert(tree_lock === undefined || typeof tree_lock === 'boolean', id);
  } else {
    assert((scene === 'Warplan' || scene === 'Paragon') && tree_lock === undefined, id);
  }
  assert(Array.isArray(client) && client.length === 4 && client.every(Number.isSafeInteger), id);
  const [x, y, width, height] = client;
  assert(x >= 0 && y >= 0 && width > 0 && height >= 1080, id);
  assert.equal(createHash('sha256').update(fs.readFileSync(path)).digest('hex'), digest, id);
  assert(!seen.has(digest) && fs.existsSync(guide), id);
  seen.add(digest);
  ids.add(id);
}
const digest = createHash('sha256').update(JSON.stringify(inputs.map(r => [r.digest, r.client]))).digest('hex');
if (!result) {
  console.log(`Verified ${seen.size} unique original files, ordered digest ${digest}`);
  process.exit(0);
}

function median(values) {
  assert(values.length && values.every(Number.isFinite));
  values.sort((a, b) => a - b);
  const k = Math.floor(values.length / 2);
  return (values[k] + values[values.length - 1 - k]) / 2;
}

const rows = fs.readFileSync(result, 'utf8').trimEnd().split(/\r?\n/).map(JSON.parse);
assert.equal(rows.length, inputs.length);
const perArm = rows[0].timing.length / 2;
assert(Number.isSafeInteger(perArm));
const groups = new Map();
let disjoint = 0;
for (const [i, row] of rows.entries()) {
  const {id, scene, client, check_tree, tree_lock} = inputs[i];
  assert.equal(row.id, id);
  assert.deepEqual(row.size, client.slice(2));
  const kind = row.scene.split('(')[0];
  const group = kind === 'SkillTree' ? row.scene : kind;
  const expected = scene ?? (check_tree ? 'SkillTree(Fullscreen)' : null);
  assert(expected === row.scene || expected === kind, id);
  assert([row.first_us, row.cpu_us, row.finish_us].every(v => Number.isSafeInteger(v) && v >= 0), id);
  if (check_tree) {
    assert(typeof row.probe.cpu === 'string' && row.probe.tests > 0, id);
    assert.equal(row.probe.cpu, row.probe.gpu, id);
    assert.equal(row.probe.locked, tree_lock ?? true, id);
  } else if (kind === 'Warplan') {
    const {anchors, plans, searches} = row.probe;
    assert(typeof anchors === 'boolean' && Number.isSafeInteger(plans) && plans > 0, id);
    assert(Number.isSafeInteger(searches) && searches >= 0 && searches <= plans, id);
  } else {
    assert.equal(row.probe.projection.length, 3, id);
    assert(row.probe.projection.every(v => Number.isFinite(v) && v >= 0), id);
  }
  assert.equal(row.timing.length, perArm * 2, id);
  for (const [j, [enabled, wall, gpu]] of row.timing.entries()) {
    // Ten warm-up calls precede this trace, so the retained order is ABBA.
    assert.equal(enabled, j % 4 === 1 || j % 4 === 2, id);
    assert(Number.isFinite(wall) && wall >= 0, id);
    if (gpu === null) disjoint++;
    else assert(Number.isFinite(gpu) && gpu >= 0, id);
  }
  if (!groups.has(group)) groups.set(group, []);
  groups.get(group).push(row);
}

const summary = {};
for (const [group, samples] of groups) {
  const out = summary[group] = {
    images: samples.length,
    firstInGroup_us: samples[0].first_us,
    first_us: median(samples.map(r => r.first_us)),
    cpu_us: median(samples.map(r => r.cpu_us)),
    finish_us: group === 'Warplan' ? null : median(samples.map(r => r.finish_us)),
  };
  if (group === 'Warplan') {
    out.plans = samples.reduce((n, r) => n + r.probe.plans, 0);
    out.searches = samples.reduce((n, r) => n + r.probe.searches, 0);
    out.searchImages = samples.filter(r => r.probe.searches).length;
    out.fallback = samples.filter(r => !r.probe.anchors).length;
  }
  if (group.startsWith('SkillTree')) out.locked = samples.filter(r => r.probe.locked).length;
  if (!perArm) continue;
  for (const [name, index] of [['gpu_us', 2], ['wall_us', 1]]) {
    const pairs = samples.map(r => [false, true].map(on =>
      median(r.timing.filter(t => t[0] === on && t[index] !== null).map(t => t[index]))));
    out[name] = {
      off: median(pairs.map(p => p[0])),
      on: median(pairs.map(p => p[1])),
      pairedDelta: median(pairs.map(([off, on]) => on - off)),
    };
  }
}
console.log(JSON.stringify({digest, perArm, disjoint, summary}, null, 2));
