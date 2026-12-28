'use strict';
// One pair of original D4_REAL_SEQUENCE runs per segment. Never compare
// across a recording gap or count repeated timing runs as new originals.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const rows = file => fs.readFileSync(file, 'utf8').trim().split(/\r?\n/).map(JSON.parse);
const files = process.argv.slice(2);
assert(files.length && files.length % 2 === 0, 'Expected columns.jsonl offsets.jsonl [columns.jsonl offsets.jsonl ...]');
const metric = values => {
  const sorted = values.filter(Number.isFinite).sort((a, b) => a - b);
  const q = p => sorted[Math.ceil(p * sorted.length) - 1] ?? null;
  return {n: sorted.length, missing: values.length - sorted.length, p50: q(.5), p95: q(.95)};
};
const pose = ({skill_profile, wall_us, controls, ...row}) => {
  if (!controls) return {...row, controls};
  const {us, ...geometry} = controls;
  return {...row, controls: geometry};
};
const score = word => Math.fround((word >>> 10) / 4194303);
function verify(t, type, locked, rails, id) {
  assert.equal(t.layout, type, id);
  assert.equal(t.prior_locked, locked, id);
  assert(t.gpu_us === null || Number.isFinite(t.gpu_us) && t.gpu_us >= 0, id);
  assert(Array.isArray(t.winners) && t.winners.length === 96 &&
    t.winners.every(w => Number.isSafeInteger(w) && w >= 0 && w <= 0xffffffff), id);
  assert([t.skipped_offsets, t.cache_hits, t.low_variance, t.template_passes].every(
    x => Number.isSafeInteger(x) && x >= 0), id);
  assert(t.skipped_offsets <= 63, id);
  assert.equal(t.visible_slots, rails.filter(Boolean).length, id);
  if (!locked || type === 'columns') assert.equal(t.skipped_offsets, 0, id);
  const skipped = t.skipped_offsets.toString(2).split('1').length - 1;
  assert.equal(t.cache_hits + t.low_variance + t.template_passes + 9 * skipped, t.visible_slots * 10, id);
  return skipped;
}
function compare(base, candidate) {
  assert.equal(base.length, candidate.length);
  assert(base.length > 0);
  let prev, invalid = 0;
  const verified = [];
  for (const [i, a] of base.entries()) {
    const b = candidate[i], id = a.id;
    assert(a.sequence && b.sequence, 'Original recording metadata required');
    assert.deepEqual(pose(a), pose(b), id);
    if (prev) {
      assert.equal(a.sequence.frame_id, prev.frame_id + 1, id);
      assert(a.sequence.timestamp_ms > prev.timestamp_ms, id);
    }
    const locked = prev?.identity.state === 'locked';
    prev = a.sequence;
    if (a.capture === 'InvalidFrame') { invalid++; continue; }
    const left = a.skill_profile, right = b.skill_profile, rails = a.bar?.rails ?? [0, 0, 0, 0, 0, 0];
    assert.equal(rails.length, 6, id);
    verify(left, 'columns', locked, rails, id);
    const skipped = verify(right, 'offsets', locked, rails, id);
    for (let slot = 0; slot < 6; slot++) {
      const start = slot * 16, skip = !!(right.skipped_offsets & (1 << slot));
      const end = start + (skip ? 8 : 16);
      assert.deepEqual(left.winners.slice(start, end), right.winners.slice(start, end), id);
      if (!skip) continue;
      const [best, next] = left.winners.slice(start, end).sort((x, y) => y - x).map(score);
      assert(rails[slot] && best >= Math.fround(.85) && Math.fround(best - next) >= Math.fround(.16), id);
      assert(right.winners.slice(end, start + 16).every(v => v === 0), id);
    }
    verified.push({left, right, skipped, locked, baseUs: a.wall_us, candidateUs: b.wall_us});
  }
  return {verified, invalid};
}
function summarize(items) {
  const sum = f => items.reduce((n, x) => n + f(x), 0);
  return {frames: items.length, visibleSlots: sum(x => x.left.visible_slots), skippedSlots: sum(x => x.skipped),
    templates: [sum(x => x.left.template_passes), sum(x => x.right.template_passes)],
    skillGpuUs: [metric(items.map(x => x.left.gpu_us)), metric(items.map(x => x.right.gpu_us))],
    replayWallUs: [metric(items.map(x => x.baseUs)), metric(items.map(x => x.candidateUs))]};
}
const segments = [], total = [];
for (let i = 0; i < files.length; i += 2) {
  const {verified, invalid} = compare(rows(files[i]), rows(files[i + 1]));
  segments.push({invalid, all: summarize(verified), priorLocked: summarize(verified.filter(x => x.locked))});
  total.push(...verified);
}
console.log(JSON.stringify({all: summarize(total), priorLocked: summarize(total.filter(x => x.locked)), segments}, null, 2));
