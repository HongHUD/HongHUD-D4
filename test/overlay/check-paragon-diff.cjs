'use strict';
// Compare two complete check_paragon runs using identical, verified inputs.
// The old output is a regression reference, never a source of game labels.
// node check-paragon-diff.cjs [--phase6] <manifest> <before.jsonl> <after.jsonl> [<before> <after> ...]
// node check-paragon-diff.cjs --current <manifest> <guide.json> <main.jsonl> <after.jsonl> [...]
const fs = require('node:fs');
const assert = require('node:assert/strict');
const {checkGuideFields} = require('./replay-fields.cjs');
const {checkPartial, checkGlyphLabels} = require('./paragon-positions.cjs');
const {createHash} = require('node:crypto');
const args = process.argv.slice(2);
const mode = args[0]?.startsWith('--') ? args.shift() : null;
assert.ok([null, '--phase6', '--current'].includes(mode), 'Unknown comparison mode');
const archive = mode === '--phase6', manual = mode === '--current';
const phase6 = require('../baselines/phase6-paragon.json');
const partial = require('../baselines/partial-paragon.json');
const stride = manual ? 3 : 2;
const [manifest, ...pairs] = args;
assert.ok(manifest && pairs.length && pairs.length % stride === 0, 'Provide a manifest and complete replay groups');
const inputs = JSON.parse(fs.readFileSync(manifest, 'utf8'));
const ids = inputs.map(x => x.id);
assert.ok(ids.length && ids.length === new Set(ids).size);
const hashes = new Set();
const digest = value => createHash('sha256').update(JSON.stringify(value)).digest('hex');
const originals = [];
for (const x of inputs) {
  assert.ok(x.check_paragon && x.scene === 'Paragon' && x.client[3] >= 1080, x.id);
  const sha = createHash('sha256').update(fs.readFileSync(x.path)).digest('hex');
  assert.ok(!hashes.has(sha), 'Duplicate original ' + x.id);
  hashes.add(sha);
  originals.push([x.id, x.client, sha]);
}
// The reviewed entries are zero-based positions in the original release
// output. They identify evidence gaps, not hand labels for the game state.
const pending = new Map();
if (mode) {
  assert.equal(digest(originals), phase6.originalsSha256, 'Different original, client, or order');
  for (const run of (manual ? partial : phase6).runs) {
    pending.set(manual ? run.referenceSha256 : run.centersSha256, run);
  }
  assert.equal(pending.size, 4);
  assert.equal(pairs.length, stride * pending.size, 'Supply each reviewed group once');
}
function load(file, historical = false) {
  const rows = fs.readFileSync(file, 'utf8').trim().split(/\r?\n/).map(JSON.parse);
  assert.deepEqual(rows.map(r => r.id), ids, file);
  return rows.map((r, i) => {
    assert.deepEqual(r.size, inputs[i].client.slice(2), r.id);
    assert.ok(r.scene.startsWith('Paragon('), r.id);
    if (historical && (mode || Object.hasOwn(r, 'board_start'))) {
      assert.equal(r.board_start?.event, 'waiting_paragon_class', r.id + ' requires historical output');
    } else if (!historical) {
      checkGuideFields(r);
    }
    const {solve_us, render_us, centers, ...display} = r.board_draw;
    assert.equal(centers.length, display.marks, r.id);
    return {centers, display, scene:r.scene};
  });
}
const totals = {originals:ids.length, runs:0, labels:0, hints:0, centers:0, unknown:{}};
const added = {frames:0, Node:0, Glyph:0, unknown:0, maxAxisError:0, maxPitchError:0};
let observedNames;
let glyphLabels = 0;
for (let i = 0; i < pairs.length; i += stride) {
  const old = load(pairs[i + stride - 2], true), current = load(pairs[i + stride - 1], archive);
  const key = digest(manual ? old : old.map(row => row.centers));
  const run = pending.get(key);
  if (mode) assert.ok(pending.delete(key), 'Repeated or unrecognized baseline for ' +
    (manual ? partial.referenceRevision : phase6.revision));
  let guide;
  if (manual) {
    const bytes = fs.readFileSync(pairs[i]);
    assert.equal(createHash('sha256').update(bytes).digest('hex'), run.guideSha256, 'Wrong guide for reference');
    guide = JSON.parse(bytes);
  }
  const names = current.map(v => v.display.labels.map(l => l.name).sort());
  if (observedNames) assert.deepEqual(names, observedNames, 'The guide changed an observed board name or rotation');
  observedNames = names;
  for (const [j, {centers, display}] of current.entries()) {
    const id = ids[j];
    assert.equal(current[j].scene, old[j].scene, id);
    totals.runs++;
    totals.labels += display.labels.length;
    totals.hints += display.labels.filter(l => l.hint).length;
    totals.centers += centers.length;
    if (manual) {
      glyphLabels += checkGlyphLabels(id, current[j], guide);
      delete display.glyph_labels; // Already checked above. Historical replay lacks this field.
      if (checkPartial(id, old[j], current[j], guide, added)) continue;
    }
    assert.deepEqual(display, old[j].display, id);
    for (const [n, center] of centers.entries()) {
      const before = old[j].centers[n];
      assert.deepEqual(center.slice(0, 4), before.slice(0, 4), id);
      const location = id + '/' + n;
      assert.equal(center.length, 5, location);
      assert.ok([true, false, null].includes(center[4]), location);
      const reason = archive && ['clippedNodes', 'coveredNodes', 'uncertainGates']
        .find(k => run[k][id]?.includes(n));
      if (!reason) {
        assert.equal(center[4], before[4], location);
        continue;
      }
      assert.equal(center[3], reason === 'uncertainGates' ? 'Gate' : 'Node', location);
      assert.equal(before[4], reason === 'coveredNodes', location);
      assert.equal(center[4], null, location + ' must remain unknown');
      totals.unknown[reason] = (totals.unknown[reason] || 0) + 1;
    }
  }
}
assert.ok(totals.labels && totals.centers, 'Missing rendered labels or node positions');
assert.equal(pending.size, 0);
if (archive) {
  assert.deepEqual(totals, {originals:17, runs:68, labels:92, hints:51, centers:876,
    unknown:{clippedNodes:66, coveredNodes:6, uncertainGates:5}});
}
if (manual) {
  assert.deepEqual(totals, {originals:17, runs:68, labels:92, hints:51, centers:1216, unknown:{}});
  const {frames, Node, Glyph, unknown} = added;
  assert.deepEqual({frames, Node, Glyph, unknown}, {frames:10, Node:331, Glyph:9, unknown:31});
  // The archived transition counts have no meaning for a main-to-current comparison.
  delete totals.unknown;
  totals.retained = totals.centers - Node - Glyph;
  totals.glyphLabels = glyphLabels;
  totals.additional = added;
}
console.log(JSON.stringify(totals, null, 2));
