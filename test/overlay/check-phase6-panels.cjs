'use strict';
// node test/overlay/check-phase6-panels.cjs --prepare <verified.json> <new directory>
// node test/overlay/check-phase6-panels.cjs <manifests> <results> <selection.json> <second-selection.json>
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {createHash} = require('node:crypto');
const base = require('../baselines/phase6-panels.json');
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const digest = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const args = process.argv.slice(2);
const [input, output, selection, second] = args;
assert.equal(args.length, input === '--prepare' ? 3 : 4, 'See usage in check-phase6-panels.cjs');
const seen = new Set();

function original(item, ref) {
  assert.equal(item?.id, ref.id);
  assert.deepEqual(item.client, ref.client, ref.id);
  assert.ok(item.client[3] >= 1080 && !seen.has(ref.sha256), ref.id);
  assert.equal(digest(item.path), ref.sha256, ref.id);
  seen.add(ref.sha256);
}

if (input === '--prepare') {
  const list = read(output);
  const originals = new Map(list.map(o => [o.id, o]));
  assert.equal(list.length, originals.size);
  const files = Object.entries(base.groups).map(([group, refs]) => {
    const entries = refs.map(ref => {
      const source = originals.get(ref.id);
      original(source, ref);
      const {id, client, scene} = ref;
      const item = {id, path:source.path, client, scene};
      if (group === 'sidebar') Object.assign(item, {check_tree:true, tree_lock:ref.lock});
      return item;
    });
    return [group, entries];
  });
  // Reuse the exact originals with a second real guide. Only inspect the
  // bar here, since the tree inspection is tied to the first selection.
  const bars = files.filter(([group]) => group !== 'wheel').flatMap(([, entries]) =>
    entries.map(({id, path, client, scene}) => ({id, path, client, scene})));
  files.push(['bar-alt', bars]);
  fs.mkdirSync(selection);
  for (const [group, entries] of files) {
    fs.writeFileSync(path.join(selection, group + '.json'), JSON.stringify(entries, null, 2), {flag:'wx'});
  }
  console.log('Prepared verified originals', seen.size);
  process.exit(0);
}

assert.equal(digest(selection), base.selectionSha256, 'Use the reviewed selection');
assert.equal(digest(second), base.secondSelectionSha256, 'Use the reviewed second selection');
const {build, variant} = read(selection);
function wheelGoals(selected) {
  const {build:b, variant:v} = read(selected);
  assert.equal(b.class, build.class);
  const items = b.variants[v].source.charms;
  const catalog = require('../../data/scene-charms.json');
  return Array.from({length:7}, (_, i) => {
    if (!items[i]?.key) return null;
    const matches = b.charmCatalog[i ? 'charm' : 'seal'].filter(r => r.key === items[i].key);
    assert.equal(matches.length, 1);
    const [entry] = matches;
    assert.equal(entry.icon, items[i].icon);
    if (entry.quality !== 'Set') return {member:null};
    const member = catalog[entry.icon];
    assert.ok(member && entry.name.endsWith('之' + member));
    return {member};
  });
}
const wheelPlans = [selection, second].map(wheelGoals);
const results = name => fs.readFileSync(path.join(output, name + '.jsonl'), 'utf8')
  .trim().split(/\r?\n/).map(JSON.parse);
const positive = results('wheel-match');
assert.deepEqual(positive.map(r => r.id), base.groups.wheel.map(r => r.id));

function checkWheel(row, ref, goals) {
  const {wheel:w, id} = row;
  assert.equal(row.scene, ref.scene, id);
  assert.deepEqual(row.size, ref.client.slice(2), id);
  assert.equal(w.locks, ref.locks.reduce((mask, n) => mask | 1 << n, 0), id);
  assert.equal(w.controller_focus, ref.focus, id);
  if (ref.focus !== null) {
    assert.equal(row.input_tabs.panel_input, 'Xbox', id);
    assert.ok(ref.locks.includes(ref.focus));
  }
  assert.equal(w.authorized_focus, null, id);
  // Covered inscriptions cannot prove a match, a conflict, or an empty slot.
  const members = base.wheelMembers.map((v, j) => ref.members.includes(j) ? v : null);
  assert.deepEqual(w.members, members, id);
  const matches = goals.map((g, j) => !!members[j] && g?.member === members[j]);
  const conflicts = goals.map((g, j) => !!members[j] && !!g && !matches[j]);
  const bits = list => list.reduce((mask, v, j) => v ? mask | 1 << j : mask, 0);
  assert.equal(w.matched, bits(matches), id);
  assert.equal(w.conflicts, bits(conflicts), id);
  assert.deepEqual(w.targets, goals.map(Boolean), id);
  assert.deepEqual(w.paint.icons, w.targets, id);
  assert.deepEqual(w.paint.slots, Array(7).fill(false), id);
  assert.deepEqual(w.paint.green.map(n => n > 0), matches, id);
  return matches.filter(Boolean).length;
}
function barGoals({build:b, variant:v}) {
  const goals = b.variants[v].source.equipSkills.map(t => {
    const skills = b.classCatalog.skills.filter(s => s.char === b.class && s.key === t.key);
    assert.equal(skills.length, 1);
    return skills[0].icon;
  });
  assert.equal(new Set(goals).size, 6);
  return goals;
}
const barPlans = [barGoals({build, variant}), barGoals(read(second))];
const alternate = results('bar-alt');
const altManifest = read(path.join(input, 'bar-alt.json'));
const barRefs = [...base.groups.sidebar, ...base.groups.left, ...base.groups.partial];
assert.deepEqual(alternate.map(r => r.id), barRefs.map(r => r.id));
assert.deepEqual(altManifest.map(r => r.id), barRefs.map(r => r.id));
const report = {slots:0, unknownSlots:0, corrections:[0, 0], absent:[0, 0],
  locks:0, members:0, lockedFocus:0, checks:[0, 0],
  sidebarNodes:0, visibleUnlocated:0, unlocated:[]};

function checkBar(row, ref, icons, index) {
  const {id, assignment:a, bar} = row;
  assert.equal(row.scene, ref.scene, id);
  assert.deepEqual(row.size, ref.client.slice(2), id);
  assert.deepEqual(bar, row.cpu_bar, id);
  assert.deepEqual(bar.client, row.size, id);
  assert.deepEqual(a.icons, icons, id);
  const complete = !icons.includes(null);
  const targets = barPlans[index].map((icon, j) => {
    const actual = icons.indexOf(icon) + 1 || null;
    return {icon, target:j + 1, actual, absent:complete && !actual};
  });
  assert.deepEqual(a.bindings, targets, id);
  const corrections = targets.flatMap(({actual, target}) => {
    if (!actual || actual === target) return [];
    const bounds = bar.slot_bounds[actual - 1];
    assert.ok(bounds && bounds[2] > 0 && bounds[3] > 0, id);
    return [{bounds, target}];
  });
  assert.deepEqual(a.corrections, corrections, id);
  assert.equal(a.page, false, id);
  assert.equal(a.arsenal, null, id);
  assert.equal(a.summary, null, id);
  assert.deepEqual(a.marks, [], id);
  report.absent[index] += targets.filter(t => t.absent).length;
  report.corrections[index] += corrections.length;
}

for (const [group, refs] of Object.entries(base.groups)) {
  const manifest = read(path.join(input, group + '.json'));
  const rows = results(group);
  assert.deepEqual(rows.map(r => r.id), manifest.map(m => m.id));
  assert.deepEqual(rows.map(r => r.id), refs.map(r => r.id));
  for (const [i, ref] of refs.entries()) {
    const {id, scene, client} = ref;
    original(manifest[i], ref);
    assert.equal(manifest[i].scene, scene, id);
    const row = rows[i];
    assert.deepEqual(row.size, client.slice(2), id);
    assert.equal(row.scene, scene, id);
    if (group === 'wheel') {
      report.checks[0] += checkWheel(row, ref, wheelPlans[0]);
      report.checks[1] += checkWheel(positive[i], ref, wheelPlans[1]);
      if (ref.focus !== null) report.lockedFocus++;
      report.locks += ref.locks.length;
      report.members += ref.members.length;
      continue;
    }
    const icons = (ref.barPowers ?? base.barPowers).map(power => {
      if (power === null) return null; // No reliable whole slot, not proof of an empty one.
      const entries = build.classCatalog.skills.filter(s => s.char === build.class && s.id === power);
      assert.equal(entries.length, 1);
      return entries[0].icon;
    });
    const j = barRefs.indexOf(ref);
    assert.deepEqual(altManifest[j], {id, path:manifest[i].path, client, scene}, id);
    checkBar(row, ref, icons, 0);
    checkBar(alternate[j], ref, icons, 1);
    report.slots += icons.filter(Boolean).length;
    report.unknownSlots += icons.filter(icon => icon === null).length;
    if (group === 'sidebar') {
      assert.equal(manifest[i].check_tree, true, id);
      assert.equal(manifest[i].tree_lock, ref.lock, id);
      assert.equal(row.drawn.locked, ref.lock, id);
      assert.deepEqual(row.drawn.control_ink, [0], id);
      assert.equal(row.drawn.nodes.length > 0, ref.lock, id);
      assert.equal(row.drawn.canvas_ink > 0, ref.lock, id);
      const expected = ref.lock ? build.variants[variant].nodes.map(n => n.id) : [];
      const {progress, nodes} = row.drawn;
      assert.deepEqual(progress.map(n => n.id).sort(), expected.sort(), id);
      assert.deepEqual(progress.filter(n => n.located).map(n => n.id), nodes.map(n => n[0]), id);
      report.sidebarNodes += nodes.length;
      report.visibleUnlocated += progress.filter(n => n.visible && !n.located).length;
      if (!ref.lock) report.unlocated.push(id);
    }
  }
}
assert.deepEqual(report, {slots:72, unknownSlots:6, corrections:[22, 23], absent:[0, 40],
  locks:30, members:46, lockedFocus:3,
  checks:[0, 12], sidebarNodes:42, visibleUnlocated:9, unlocated:['628']});
console.log(JSON.stringify({originals:seen.size, ...report}, null, 2));
