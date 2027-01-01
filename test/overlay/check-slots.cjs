'use strict';
// node check-slots.cjs --prepare logs cases.json
// node check-slots.cjs --feedback original1.png original2.png selection.json cases.json [results.jsonl]
// node check-slots.cjs logs cases.json selection.json results.jsonl [rapid-fresh.jsonl rapid-polls.jsonl]
// --historical checks the old default-slot implementation. Current expectations
// come from inspecting the equipped item and sockets, without an input trace.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {createHash} = require('node:crypto');
const base = require('../baselines/phase4-slots.json');
const args = process.argv.slice(2);
const historical = args[0] === '--historical';
if (historical) args.shift();
const compared = require('../baselines/phase4-compared.json');
const prepare = args[0] === '--prepare';
if (prepare) args.shift();
const [logs, cases, selection, output] = args;
const hash = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const lines = file => fs.readFileSync(file, 'utf8').trimEnd().split(/\r?\n/).map(line => JSON.parse(line));
const json = file => JSON.parse(fs.readFileSync(file, 'utf8'));
// Player-confirmed full clients, no pointer or key trace. Target indices
// refer only to the pinned offline guide used by the original slot checks.
if (args[0] === '--feedback') {
  assert(!historical && !prepare && [5,6].includes(args.length));
  const [,first,second,guide,manifest,result] = args;
  const pins = require('../baselines/slot-feedback.json');
  assert.equal(hash(guide), base.selectionSha256, 'Different slot guide');
  const originals = pins.map(({id,client,sha256},i) => {
    const file = path.resolve([first,second][i]);
    assert.equal(hash(file),sha256,id);
    return {id, path:file, client, expected:'left', expect_panel:true};
  });
  if (!result) fs.writeFileSync(manifest, JSON.stringify(originals), {flag:'wx'});
  else {
    assert.deepEqual(json(manifest), originals);
    const rows = lines(result);
    assert.deepEqual(rows.map(r=>r.id), pins.map(p=>p.id));
    for (const [i, row] of rows.entries()) {
      assert.deepEqual(row.targets, pins[i].targets, row.id);
      assert.equal(row.choice.secondary, true, row.id);
      assert.equal(row.new, 'left', row.id);
      for (const draw of [row.paint, row.text_paint]) {
        assert.ok(draw?.ink > 0, row.id);
        assert.deepEqual(draw.bounds, draw.layout, row.id);
        const [x,y,w,h] = draw.bounds;
        assert(x >= 0 && y >= 0 && y+h <= originals[i].client[3] &&
          row.new_cards.filter(Boolean).every(([left])=>x+w <= left), row.id);
      }
    }
    console.log('Verified both original slots, target cards and text layouts');
  }
  process.exit(0);
}
assert(prepare ? args.length === 2 : args.length === 4 || (!historical && args.length === 6),
  'See check-slots.cjs for usage');
const runs = new Map();
for (const [name, pins] of Object.entries(base.runs)) {
  const events = path.join(logs, name, 'events.jsonl');
  const manifest = path.join(logs, name, 'manifest.json');
  assert.equal(hash(events), pins.events, name);
  assert.equal(hash(manifest), pins.manifest, name);
  runs.set(name, {fresh: lines(events).filter(e => e.fresh), frames: json(manifest)});
}
const seen = new Set();
const inputs = base.cases.map(({id, run, frame, direction}) => {
  const {fresh, frames} = runs.get(run);
  const e = fresh[frame - 1], ref = frames[frame - 1];
  const file = path.resolve(logs, run, ref.file);
  assert.deepEqual([e.file, e.size, e.start, e.source], [ref.file, ref.client, ref.start_us, ref.source_us], id);
  assert(e.size[1] >= 1080 && fs.statSync(file).size === e.size[0] * e.size[1] * 4, id);
  assert.equal(hash(file), ref.sha256, id);
  assert(!seen.has(ref.sha256), 'Duplicate source ' + id);
  seen.add(ref.sha256);
  const item = {id, path: file, client: [0, 0, ...e.size], pointer: e.pointer};
  if (direction) item.expected = direction;
  return item;
});
if (prepare) {
  fs.writeFileSync(cases, JSON.stringify(inputs), {flag: 'wx'});
  console.log('Verified original slot captures', inputs.length);
  process.exit(0);
}
assert.deepEqual(json(cases), inputs, 'Changed original, pointer or direction');
assert.equal(hash(selection), base.selectionSha256, 'Different guide');
const {build, variant} = json(selection);
const targets = build.variants[variant].gearAffixes;
const rows = lines(output);
assert.deepEqual(rows.map(r => r.id), inputs.map(i => i.id), 'Replay order');
const report = {comparisons: 0, worn: 0, nonEquipment: 0, image: 0, text: 0};
for (const [i, r] of rows.entries()) {
  const {id, run, frame, worn, direction} = base.cases[i];
  const visual = historical ? undefined : compared[id];
  const slot = visual?.slot ?? base.cases[i].slot;
  const hand = visual?.hand ?? worn;
  const e = runs.get(run).fresh[frame - 1];
  assert.equal(r.input, e.input, id);
  assert.equal(r.card_transition, false, id);
  assert.equal(r.scene, 'Equipment', id);
  const key = visual ? (r.input === 'Xbox' ? 'Y' : 'Alt') : null;
  if (!historical) assert.equal(r.compare_key, key, id);
  assert.equal(r.alt_switch, historical ? r.input === 'KeyboardMouse' && slot === '剑' : key === 'Alt', id);
  if (!slot) {
    assert.deepEqual(r.targets, [null, null], id);
    assert.deepEqual([r.index, r.panel, r.paint, r.text_paint, r.choice], Array(5).fill(null), id);
    report.nonEquipment++;
    continue;
  }
  // Indices are specific to this digest-pinned snapshot, never game slot IDs.
  const index = slot === '剑' ? (hand === 'off' ? 11 : 6) : targets.findIndex(t => t.slot === slot);
  assert.equal(targets[index]?.slot, slot, id);
  assert.equal(r.index, index, id);
  assert.deepEqual(r.targets, [index, worn ? null : index], id);
  if (slot === '剑' || slot === '戒指一' || slot === '戒指二') {
    assert.deepEqual(r.choice, {lone_worn: !!worn, rails: [worn === 'main', worn === 'off'],
      ...(historical ? {} : {comparison:visual ? {slot:hand === 'off' || slot === '戒指二'} : null}),
      secondary: hand === 'off' || slot === '戒指二'}, id);
  }
  if (direction) assert.equal(r.new, direction, id);
  const cards = r.new_cards.filter(Boolean);
  assert.equal(cards.length, worn ? 1 : 2, id);
  report[worn ? 'worn' : 'comparisons']++;
  assert.deepEqual(r.panel, r.paint.layout, id);
  for (const [mode, paint] of [['image', r.paint], ['text', r.text_paint]]) {
    assert(paint.ink > 0, id);
    assert.deepEqual(paint.bounds, paint.layout, id);
    const [x, y, w, h] = paint.bounds;
    assert(x >= 0 && y >= 0 && w > 0 && h > 0 && x + w <= e.size[0] && y + h <= e.size[1], id);
    assert(cards.every(([left, , width]) => r.new === 'left' ? x + w <= left :
      r.new === 'right' && x >= left + width), 'Guide overlaps tooltip ' + id);
    report[mode]++;
  }
}
if (args.length === 6) {
  // Verified rapid02 original: the pointer and hovered axe are stationary.
  // At 625 the equipped sword changes from the socketed main hand to the
  // empty-socket off hand. No key timestamps were recorded.
  const [fresh,polls] = args.slice(4);
  require('node:child_process').execFileSync(process.execPath, [
    path.join(__dirname,'live-capture/check.cjs'),'--replay',fresh,polls,path.join(logs,'rapid02'),
  ], {windowsHide:true});
  const events = [...lines(fresh), ...lines(polls)].filter(e=>e.ordinal >= 624)
    .sort((a,b)=>a.start_us-b.start_us);
  const first = events[0];
  assert.equal(first.ordinal,624);
  assert.deepEqual(first.published,[6,6], 'main hand should already be visible');
  const changed = events.filter(e=>e.ordinal>=625);
  const tracksFocus = events.some(e=>Object.hasOwn(e,'same_focus'));
  let resolved = false;
  for (const event of changed) {
    assert.equal(event.segment_start,first.segment_start);
    assert.deepEqual(event.pointer,first.pointer);
    assert(event.published.every(index=>index===null||index===11),
      'old target after comparison changed at '+event.ordinal);
    // The original has no F8 trace. Check only that the previously read
    // primary is still identifiable while the comparison is unavailable.
    if (tracksFocus && !resolved) {
      assert.equal(event.same_focus,true,'lost hovered item at '+event.ordinal);
    }
    resolved ||= event.published.every(index=>index===11);
  }
  assert(resolved, 'missing off-hand comparison');
  report.sameFocus = tracksFocus ? true : null;
  report.switch = 'main to off hand';
}
console.log(JSON.stringify(report));
