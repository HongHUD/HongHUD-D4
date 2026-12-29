'use strict';
// node test/overlay/check-crafting.cjs --targets exports targets.jsonl
// node test/overlay/check-crafting.cjs --prepare verified.json new-dir
// node test/overlay/check-crafting.cjs --frames selection.json still.json still.jsonl smith.json smith.jsonl vendor.json vendor.jsonl alternate.json alternate-still.jsonl
// All inputs are local. Stills carry no scene history. The two recordings
// must use their original WGC metadata with D4_REAL_SEQUENCE.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {createHash} = require('node:crypto');
const base = require('../baselines/phase7-crafting.json');
const catalog = require('../../src/shared/catalog.json');
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const lines = file => fs.readFileSync(file, 'utf8').trim().split(/\r?\n/).map(JSON.parse);
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const key = ({build:b, variant}) =>
  ({channel:b.source.channel, id:b.bd, revision:b.source.revision, variant});
const letters = s => s?.replace(/[^\p{Alphabetic}]/gu, '') || '';

// Independently recover expected labels from the selected original mods.
// Excluded mods can still collide with a visible masterwork target.
function checkTargets(folder, output) {
  const reports = new Map();
  const rows = lines(output);
  for (const {gear, ...which} of rows) {
    const k = JSON.stringify([which.channel, which.id, which.revision, which.variant]);
    assert(!reports.has(k), 'duplicate source/selection ' + k);
    reports.set(k, gear);
  }
  const stats = {variants:0, items:0, enchant:0, recipes:0, master:0,
    unique:0, sameName:0, incomplete:0};
  for (const file of fs.readdirSync(folder).filter(f => f.endsWith('.json'))) {
    const {build:b, variant} = read(path.join(folder, file));
    const identity = JSON.stringify([b.source.channel, b.bd, b.source.revision, variant]);
    const v = b.variants[variant];
    const core = new Set((b.coreAffixes || []).map(letters));
    const expected = [];
    stats.variants++;
    for (const [slotId, item] of Object.entries(v.source.gear)) {
      stats.items++;
      if (!item.mods.length) continue;
      const slot = catalog.slots[slotId] || catalog.types[item.itemType];
      assert(slot, file + '/' + slotId);
      const goal = v.gearAffixes.find(g => g.name === item.name && g.slot === slot);
      assert(goal, 'missing projected slot ' + file + '/' + slotId);
      const labels = item.mods.map(m => letters(b.gearMods[m.name]?.label));
      const picked = item.mods.filter(m => m.critLevel);
      const gear = {slot, enchant:[], master:null, recipes:[]};
      for (const mod of item.mods) {
        const row = b.gearMods[mod.name];
        if (!row || mod.name.startsWith('X2_Transfiguration_')) continue;
        const label = letters(row.label);
        assert(goal.labels.includes(row.label + (row.tempered ? '（回火）' : '')), file);
        if (row.tempered) {
          assert(row.itemType.includes(item.itemType));
          assert(row.charType.includes(b.class) || row.charType.includes('Generic'));
          gear.recipes.push([letters(row.groupName), label]);
          stats.recipes++;
        } else {
          gear.enchant.push([label, core.has(label)]);
          stats.enchant++;
        }
        if (picked.length === 1 && mod.critLevel === 1) {
          const unique = labels.filter(n => n === label).length > 1 ? false :
            labels.every(Boolean) ? true : null;
          gear.master = {key:mod.name, label, unique, by_label:unique === true};
          stats.master++;
          stats[unique == null ? 'incomplete' : unique ? 'unique' : 'sameName']++;
        }
      }
      if (gear.enchant.length || gear.recipes.length || gear.master) expected.push(gear);
    }
    assert.deepEqual(reports.get(identity), expected, file);
    reports.delete(identity);
  }
  assert.equal(reports.size, 0, 'unexpected variant');
  assert(stats.variants > 0 && stats.recipes && stats.enchant && stats.unique && stats.sameName && stats.incomplete,
    'include both identified and ambiguous target examples');
  console.log(JSON.stringify(stats));
}

// Digest the ordered manifest without embedding local paths. The raw file,
// verified client rectangle and anonymized id are all part of the identity.
function verify(group, inputs, output, selection) {
  const ref = base.groups[group];
  assert.equal(inputs.length, ref.count);
  if (output) assert.deepEqual(output.map(o => o.id), inputs.map(o => o.id));
  const digest = createHash('sha256');
  const records = new Map();
  if (ref.first) {
    const meta = path.resolve(path.dirname(inputs[0].path), '..', 'meta.jsonl');
    assert.equal(sha(meta), ref.metadataSha256);
    for (const record of lines(meta)) records.set(record.frame_id, record);
  }
  const hashes = new Set();
  for (const [i, input] of inputs.entries()) {
    const {id, client} = input;
    const hash = sha(input.path);
    assert(!hashes.has(hash) && client[3] >= 1080, id);
    hashes.add(hash);
    digest.update(JSON.stringify([id, client, hash]) + '\n');
    if (ref.first) {
      const r = records.get(ref.first + i);
      assert.equal(path.basename(input.path), r.file, id);
      assert.equal(path.basename(path.resolve(path.dirname(input.path), '..')), ref.source, id);
      assert.equal(r.window_gen, records.get(ref.first).window_gen, id);
      if (i) assert(r.timestamp_ms > records.get(r.frame_id-1).timestamp_ms, id);
    }
    if (!output) continue;
    const {size, sequence:s, craft_detail:c} = output[i];
    assert.deepEqual(size, client.slice(2), id);
    assert.deepEqual(c.guide, selection, id);
    assert.equal(c.recorded, !!ref.first, id);
    if (ref.first) {
      const r = records.get(ref.first + i);
      assert.equal(s.frame_id, r.frame_id, id);
      assert.equal(s.timestamp_ms, r.timestamp_ms, id);
    } else {
      assert.equal(s, null, id);
    }
    if (c.card_bounds.some(Boolean) || s?.card_policy === 'Skip') assert(!c.can_craft, id);
    if (!c.can_craft || c.comparison?.blocking_card || c.comparison?.conflicting_rows)
      assert.equal(c.published, 'none', id);
    assert(c.paint, 'missing offscreen paint ' + id);
    if (c.published === 'none') assert.deepEqual(c.paint.strokes, [], id);
    if (c.published === 'ocr') {
      const colors = {Ordinary:'cyan', Pending:'white', Core:'gold', Met:'gold'};
      const marks = c.comparison.marks;
      assert(marks.length > 0, id);
      assert.deepEqual(c.paint.strokes.map(stroke => stroke.color), marks.map(m => colors[m.ink]), id);
      for (const [j,{xywh:[x,y,w,h]}] of marks.entries()) {
        const stroke = c.paint.strokes[j];
        assert.deepEqual(stroke.xywh, [x,y+h+1,w,Math.ceil(size[1]/480)], id);
        assert(stroke.pixels > 0, id);
      }
    }
    assert.equal(c.paint.extra_pixels, 0, id);
  }
  assert.equal(digest.digest('hex'), ref.manifestSha256);
  return hashes;
}

function prepare(file, out) {
  const source = read(file);
  const byId = new Map(source.map(row => [row.id,row]));
  assert.equal(byId.size, source.length);
  const groups = {};
  const metadata = {};
  for (const [group, ref] of Object.entries(base.groups)) {
    const items = ref.ids ? ref.ids.map(id => byId.get(id)) :
      source.filter(row => path.basename(path.resolve(path.dirname(row.path),'..')) === ref.source)
        .filter(row => {
          const frame = Number(path.basename(row.path).match(/^frame_(\d+)_/)?.[1]);
          return frame >= ref.first && frame < ref.first + ref.count;
        }).sort((a,b) => path.basename(a.path).localeCompare(path.basename(b.path)));
    verify(group, items);
    groups[group] = items;
    if (ref.first) metadata[group] = path.resolve(path.dirname(items[0].path),'..','meta.jsonl');
  }
  fs.mkdirSync(out);
  for (const [name, data] of Object.entries({...groups,metadata}))
    fs.writeFileSync(path.join(out,name+'.json'), JSON.stringify(data,null,2), {flag:'wx'});
}

function checkFrames(file, args) {
  assert.equal(sha(file), base.selectionSha256);
  const selected = key(read(file));
  const hashes = new Set();
  const groups = {};
  const still = read(args[0]);
  const stillById = new Map(still.map(t => [t.id,t]));
  for (const group of ['still', 'smith', 'vendor']) {
    const input = read(args.shift());
    const output = lines(args.shift());
    for (const hash of verify(group, input, output, selected)) hashes.add(hash);
    groups[group] = new Map(output.map(r => [r.id, r]));
  }
  assert.equal(hashes.size, 182);
  // Customer feedback EA01–03 has a complete foreground card. It includes
  // a darkened background under a stable result. The card must win.
  const feedback = require('../baselines/phase2-class.json').filter(r => /^EA0[1-3]$/.test(r.id));
  assert.equal(feedback.length, 3);
  for (const ref of feedback) {
    const {scene, craft_detail:c} = groups.still.get(ref.id);
    assert.equal(sha(stillById.get(ref.id).path), ref.sha256, ref.id);
    assert.deepEqual(stillById.get(ref.id).client, ref.region, ref.id);
    assert(c.raw_cards, ref.id);
    assert.equal(scene, 'Equipment', ref.id);
    assert(!c.can_craft && c.card_task === 'skip', ref.id);
    assert.equal(c.published, 'none', ref.id);
  }
  const current = groups.still.get('EA01');
  assert.equal(current.craft_labels.panel, 'Enchant');
  const decision = current.craft_detail.comparison;
  assert(decision.conflicting_rows && decision.card_check_us == null);
  assert.equal(decision.targets, null);
  assert.deepEqual(decision.marks, []);
  // With a different real target subset fewer rows are eligible, so the
  // native row-count veto alone cannot protect this same feedback image.
  const alternate = args.shift();
  assert.equal(sha(alternate), base.alternateSha256);
  const extra = lines(args.shift());
  verify('still', still, extra, key(read(alternate)));
  const second = extra.find(r => r.id === 'EA01').craft_detail.comparison;
  assert(!second.conflicting_rows && second.card_check_us != null && second.blocking_card);
  assert.equal(second.targets, null);
  assert.deepEqual(second.marks, []);
  // #1051 is an actual item with a known card in the blacksmith sequence.
  const weapon = require('../baselines/phase4-affixes.json').originals.find(r => r.id === '1051');
  const card = groups.smith.get(weapon.id);
  assert.equal(sha(stillById.get(weapon.id).path), weapon.sha256);
  assert(card.craft_detail.card_bounds.some(Boolean));
  assert.equal(card.craft_labels.panel,'Temper');
  assert(!card.craft_detail.can_craft);
  // Check the manually reviewed body content independently of the gear plan.
  // On #1352 the panel has an item image but no unique name/type text.
  for (const ref of base.originals) {
    const t = stillById.get(ref.id);
    assert.equal(sha(t.path), ref.sha256, ref.id);
    assert.deepEqual(t.client, ref.client, ref.id);
    assert.equal(path.basename(path.resolve(path.dirname(t.path), '..')), ref.source, ref.id);
    const run = groups.smith.get(ref.id) || groups.vendor.get(ref.id);
    assert.equal(run.sequence.frame_id, ref.frame, ref.id);
    for (const row of [run,groups.still.get(ref.id)]) {
      assert.equal(row.craft_labels.panel, ref.panel, ref.id);
      const {comparison:details, published, recipe_lines} = row.craft_detail;
      assert.equal(published, 'none', ref.id);
      assert.equal(recipe_lines, null, ref.id);
      assert.equal(details.targets, null, ref.id);
      if (ref.stage) assert.equal(details.enchant.stage, ref.stage);
      const body = details.rows.map(r => r.text.replace(/\s/g,''));
      for (const text of ref.body) assert(body.includes(text), ref.id + ' ' + text);
    }
  }
  // Retain the original transition frames. Only check withdrawal, never
  // classify them as stable card detections, misses or positions.
  for (const id of ['1050','1350','1351','1353','1354','1355']) {
    const row = groups.smith.get(id) || groups.vendor.get(id);
    assert.equal(row.craft_detail.published, 'none', id);
    assert.deepEqual(row.craft_detail.paint.strokes, [], id);
  }
  console.log(JSON.stringify({originals:hashes.size, frames:Object.values(groups).reduce((n,m) => n + m.size, 0),
    alternateReplays:extra.length,
    covered:feedback.length + 1, reviewedBodies:base.originals.length}));
}

const [mode, first, ...args] = process.argv.slice(2);
if (mode === '--targets' && args.length === 1) checkTargets(first, args[0]);
else if (mode === '--prepare' && args.length === 1) prepare(first, args[0]);
else if (mode === '--frames' && args.length === 8) checkFrames(first, args);
else throw new Error('See usage in check-crafting.cjs');
