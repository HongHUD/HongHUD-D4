'use strict';
// node test/overlay/check-affixes.cjs --prepare originals.json rows.json guide.json [runes.json]
// node test/overlay/check-affixes.cjs selection.json rows.json rows.jsonl guide.json guide.jsonl [...]
//     [--runes alternate-selection.json runes.json runes.jsonl] ...
// The two passes test different decisions on the same originals. A point is
// inside the text, not a claimed boundary, focus, pointer, or icon centre.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const {createHash} = require('node:crypto');
const baseline = require('../baselines/phase4-affixes.json');
const refs = new Map(baseline.originals.map(r => [r.id, r]));
const json = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const hash = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const at = (rows, x, y) => rows?.find(p => p[0] === x && p[1] === y);
const contains = ([a, b, w, h], x, y) => a <= x && x < a + w && b <= y && y < b + h;
const compact = text => text.replace(/\s/g, '').replace(/^[×X]/, 'x');
const key = (ref, x, y) => [ref.id, x, y].join('/');
const [first, ...args] = process.argv.slice(2);
const firstRune = args.indexOf('--runes');
const files = firstRune === -1 ? args : args.slice(0, firstRune);
assert.equal(refs.size, baseline.originals.length);
assert.equal(new Set(baseline.originals.map(r => r.sha256)).size, refs.size);

function verify(input, ref) {
  assert.deepEqual(input.client, ref.client, 'Client ' + ref.id);
  assert(ref.client[3] >= 1080);
  assert.equal(hash(input.path), ref.sha256, 'Original ' + ref.id);
}

// Keep the historical expectations in the baseline. A previously anonymous
// rim can acquire a verified identity. Unknown stars are never negative labels.
function markers(ref) {
  const fixed = (ref.marker_rows || []).filter(([x, y]) =>
    !at(ref.sockets, x, y) && !at(ref.ambiguous_stars, x, y));
  return fixed.concat((ref.sockets || []).map(([x, y, family]) => [x, y, family]));
}

if (first === '--prepare') {
  assert([3, 4].includes(files.length), '--prepare originals.json rows.json guide.json [runes.json]');
  const source = json(files[0]);
  const originals = source.filter(r => refs.has(r.id));
  assert.equal(new Set(originals.map(r => r.id)).size, refs.size, 'Incomplete source manifest');
  assert.equal(originals.length, refs.size, 'Repeated originals');
  const rows = [], guide = [];
  for (const {id, path, client} of originals) {
    const ref = refs.get(id);
    const input = {id, path, client};
    verify(input, ref);
    rows.push({...input, bullet_rows: ref.bullet_rows || [], marker_rows: ref.exclude ? [] : markers(ref)});
    if (ref.targets) guide.push(input);
  }
  const lists = [rows, guide];
  if (files.length === 4) lists.push(guide.filter(input => refs.get(input.id).rune));
  for (const [i, data] of lists.entries()) {
    fs.writeFileSync(files[i + 1], JSON.stringify(data), {flag: 'wx'});
  }
  console.log(JSON.stringify({originals: rows.length, guide: guide.length}));
  process.exit(0);
}

assert(files.length >= 4 && files.length % 2 === 0,
  'Provide selection.json, one raw replay pair and one or more guide replay pairs');
assert.equal(hash(first), baseline.selectionSha256, 'Different guide selection');
const {build, variant} = json(first);
const plan = build.variants[variant].gearAffixes;
const seen = [new Set(), new Set()];
const summary = {
  originals: 0, guideOriginals: 0, ordinary: 0, nonOrdinary: 0, readings: 0,
  temper: 0, greater: 0, negatives: 0, sockets: {Ruby: 0, Skull: 0, Rim: 0},
  matchingGems: 0, matchedStatRows: 0, runePairsRead: 0, historicalChanges: [],
  starShapes: 0, unresolvedStarTypes: [], unresolvedRuneDetails: [], excluded: [],
  alternateRuneSelections: 0, historicalCenters: 0,
};

function rowAt(frame, x, y) {
  const matches = frame.equipment.flatMap(card => card.rows.filter(r => contains(r.rect, x, y))
    .map(row => ({card, row})));
  assert.equal(matches.length, 1, 'Missing or overlapping OCR rows ' + key(frame, x, y));
  return matches[0];
}

function checkRows(ref, frame, guided) {
  for (const [x, y, expected] of ref.bullet_rows || []) {
    const {row} = rowAt(frame, x, y);
    assert.equal(row.ordinary, expected, key(ref, x, y));
    if (!guided) summary[expected ? 'ordinary' : 'nonOrdinary']++;
  }
  for (const [x, y, expected] of ref.readings || []) {
    const {row} = rowAt(frame, x, y);
    // A diamond joined to the text can appear as a single punctuation mark.
    const actual = row.ordinary ? row.text.replace(/^。/, '') : row.text;
    assert.equal(compact(actual), expected, key(ref, x, y));
    if (!guided) summary.readings++;
  }
  for (const [x, y, target] of markers(ref)) {
    const {card, row} = rowAt(frame, x, y);
    const p = key(ref, x, y);
    const [kind, label, value] = target.split(':');
    assert(!(row.socket && row.badge), 'Conflicting icons ' + p);
    assert.equal((row.socket || row.badge)?.[0] || 'None', kind, p);
    const socket = at(ref.sockets, x, y);
    if (socket) {
      assert.equal(compact(row.socket_text), socket[3], p);
      if (!guided) summary.sockets[kind]++;
      if (ref.historicalCenters) {
        const index = ref.sockets.indexOf(socket);
        assert.deepEqual(row.socket.slice(1), ref.historicalCenters[index], 'Historical centre ' + p);
        if (!guided) summary.historicalCenters++;
      }
    } else if (!guided) {
      if (label) summary.temper++;
      else if (kind === 'Greater') summary.greater++;
      else summary.negatives++;
    }
    const before = at(ref.marker_rows, x, y)?.[2].split(':')[0];
    if (!guided && before && before !== kind) summary.historicalChanges.push([p, before, kind]);
    if (!guided || !row.badge) continue;
    for (const view of card.applied.views) {
      assert(view.trait_stamps.some(r => contains(r, ...row.badge.slice(1))), 'Missing icon stamp ' + p);
      if (label) assert(view.traits.includes('本件回火 · ' + label + ' ' + value), 'Missing temper ' + p);
    }
  }
  for (const [x, y, name, value] of ref.ambiguous_stars || []) {
    const {row, card} = rowAt(frame, x, y);
    assert(!row.socket && row.badge?.[0] === 'Star', 'Unresolved star subtype ' + key(ref, x, y));
    if (!guided) {
      summary.starShapes++;
      summary.unresolvedStarTypes.push(key(ref, x, y));
    } else for (const view of card.applied.views) {
      assert(view.traits.includes('本件强效 · ' + name + ' ' + value), 'Star reading ' + key(ref, x, y));
      assert(!view.traits.some(t => t.startsWith('本件回火 · ' + name + ' ')), 'Unverified temper ' + key(ref, x, y));
      assert(view.trait_stamps.some(r => contains(r, ...row.badge.slice(1))), 'Missing star stamp ' + key(ref, x, y));
    }
  }
}

// Geometry and text are independently checked. A visible rune pair can be
// compared with several exported targets, but only counts as one source.
function checkRunes(ref, frame, selection) {
  const {id, rune} = ref;
  const {title, names, ratio, matches, condition, effect} = rune;
  const pair = matches[selection];
  const {card} = rowAt(frame, ...title[0]);
  for (const [x, y, text] of title) {
    const found = rowAt(frame, x, y);
    assert.equal(found.card, card, id);
    assert.equal(compact(found.row.text), text, key(ref, x, y));
  }
  assert.equal(frame.equipment.length, ref.cards, id);
  for (const current of frame.equipment) {
    assert.deepEqual(current.applied?.views.map(v => v.target_index), ref.targets, id);
    const [view] = current.applied.views;
    if (current !== card || pair === null) {
      assert.deepEqual(view.runes, [false, false], id);
      assert.deepEqual(view.socket_marks, [], id);
      assert.deepEqual(view.sockets, [], id);
      continue;
    }
    assert.deepEqual(view.runes, pair, id);
    const hits = pair.filter(Boolean).length;
    const lines = [];
    if (hits === 2) {
      assert.equal(view.sockets[0], '本件 · 符文 ' + names + ' · 供品 ' + ratio, id);
      lines.push(...title.map(t => t[1]));
    } else {
      assert.equal(view.sockets[1], '实读 ' + names + ' · 命中 ' + hits + '/2', id);
    }
    if (pair[0] && condition) {
      assert(view.sockets.includes(condition.text), id);
      lines.push(...condition.lines);
    }
    if (pair[1] && effect) {
      for (const text of effect.details) assert(view.sockets.includes(text), id);
      lines.push(...effect.lines);
    }
    // The offering, repeat count and cooldown are independent observations.
    // Partial OCR of an effect cannot license a marker on that row.
    assert.equal(view.socket_marks.length, lines.length, 'Rune line count ' + id);
    lines.forEach((y, i) => {
      const [, top, , h] = view.socket_marks[i];
      assert(top <= y && y < top + h, 'Misplaced rune mark ' + id + '/' + y);
    });
    if (selection === 0) {
      summary.runePairsRead++;
      if (rune.unverified) summary.unresolvedRuneDetails.push([id, ...rune.unverified]);
    }
  }
}

function checkTargets(ref, frame) {
  const {id} = ref;
  assert.equal(frame.equipment.length, ref.cards, 'Card count ' + id);
  for (const card of frame.equipment) {
    assert.deepEqual(card.applied?.views.map(v => v.target_index), ref.targets, 'Target selection ' + id);
    for (const v of card.applied.views) {
      const labels = plan[v.target_index].labels;
      assert.equal(new Set(v.stat_targets).size, v.stats.length, 'Repeated target ' + id);
      assert.equal(v.stat_targets.length, v.stats.length);
      assert.deepEqual(v.missing, labels.filter((_, i) => !v.stat_targets.includes(i)), id);
      for (const [i, [name, core]] of v.stats.entries()) {
        assert.equal(name, labels[v.stat_targets[i]].replace(/（回火）$/, ''), 'Name ' + id);
        assert.equal(core, build.coreAffixes.includes(name), 'Core ' + id);
      }
    }
  }
  for (const [x, y, expected] of ref.stat_rows || []) {
    const {card} = rowAt(frame, x, y);
    for (const v of card.applied.views) {
      const found = v.stats.flatMap(([, , r], i) => contains(r, x, y) ? [v.stat_targets[i]] : []);
      assert.deepEqual(found, [expected], 'Stat category ' + key(ref, x, y));
    }
    summary.matchedStatRows++;
  }
  if (ref.rune) checkRunes(ref, frame, 0);
  if (!ref.sockets) return;
  const points = ref.sockets.map(([x, y]) => rowAt(frame, x, y));
  const card = points[0].card;
  assert(points.every(p => p.card === card), 'Split socket rows ' + id);
  assert.equal(new Set(points.map(p => p.row)).size, points.length, 'Duplicate socket row ' + id);
  const matches = ref.matches || [];
  for (const v of card.applied.views) {
    assert(v.complete, id);
    for (const detail of ref.traits || []) assert(v.traits.includes(detail), id);
    assert.equal(v.socket_marks.length, matches.length, 'Gem markers ' + id);
    assert.equal(v.socket_stamps.length, points.length, 'Socket stamps ' + id);
    const expected = [];
    for (const [i, {row}] of points.entries()) {
      const [x, y, family, effect] = ref.sockets[i];
      assert(contains(v.socket_stamps[i], ...row.socket.slice(1)), 'Rim not stamped ' + key(ref, x, y));
      assert(!v.stats.some(([, , rect]) => contains(rect, x, y)), 'Socket used as stat ' + key(ref, x, y));
      assert.equal(v.socket_marks.some(([, top, , h]) => y >= top && y < top + h), matches.includes(i), id);
      expected.push(family === 'Rim' ? '可见空插槽' : (matches.includes(i) ? '宝石效果相符 · ' : '宝石效果不同 · ') + effect);
    }
    const grouped = expected.length === 2 && expected[0] === expected[1] ? [expected[0] + ' ×2'] : expected;
    assert.equal(v.sockets.some(s => s.includes('攻略宝石')), !ref.differentWeapon, 'Weapon type ' + id);
    const details = v.sockets.map(s => s.replace(/^本件 · /, '')).filter(s => !s.startsWith('攻略宝石 · '));
    assert.deepEqual(details, grouped, 'Socket details ' + id);
  }
  summary.matchingGems += matches.length;
}

function replay(manifestPath, resultsPath, run) {
  const manifest = json(manifestPath);
  const output = fs.readFileSync(resultsPath, 'utf8').trim().split(/\r?\n/).map(line => JSON.parse(line));
  assert.deepEqual(output.map(r => r.id), manifest.map(r => r.id), 'Replay order');
  const guided = run !== 0;
  const used = seen[run] ??= new Set();
  for (const [j, input] of manifest.entries()) {
    const ref = refs.get(input.id);
    if (!ref || (guided && !ref.targets) || (run > 1 && !ref.rune)) continue;
    verify(input, ref);
    assert(!used.has(ref.id), 'Duplicate original ' + ref.id);
    used.add(ref.id);
    const frame = output[j];
    assert.deepEqual(frame.size, ref.client.slice(2), ref.id);
    if (ref.exclude) {
      summary.excluded.push(ref.id);
      continue;
    }
    if (run > 1) checkRunes(ref, frame, run - 1);
    else {
      checkRows(ref, frame, guided);
      if (guided) checkTargets(ref, frame);
    }
  }
}
for (let i = 0; i < files.length; i += 2) replay(files[i], files[i + 1], Number(i > 0));
for (let i = files.length; i < args.length; i += 4) {
  assert.equal(args[i], '--runes');
  const idx = baseline.runeSelections.indexOf(hash(args[i + 1]));
  assert(idx !== -1, 'Unexpected alternate rune selection');
  replay(args[i + 2], args[i + 3], idx + 2);
  assert.equal(seen[idx + 2].size, baseline.originals.filter(r => r.rune).length, 'Missing rune comparisons');
  summary.alternateRuneSelections++;
}
assert.equal(seen[0].size, refs.size, 'Missing originals');
assert.equal(seen[1].size, baseline.originals.filter(r => r.targets).length, 'Missing guide comparisons');
summary.originals = seen[0].size;
summary.guideOriginals = seen[1].size;
console.log(JSON.stringify(summary, null, 2));
