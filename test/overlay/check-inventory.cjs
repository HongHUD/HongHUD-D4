'use strict';
// node check-inventory.cjs --prepare originals.json bags.json
// node check-inventory.cjs bags.json selection.json bags.jsonl alternate.json alternate.jsonl
const fs = require('node:fs');
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const base = require('../baselines/phase4-inventory.json');
const digest = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const json = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const args = process.argv.slice(2);
const prepare = args[0] === '--prepare';
assert.equal(args.length, prepare ? 3 : 5, 'See check-inventory.cjs for usage');
const source = json(args[Number(prepare)]);
const inputs = new Map(source.map(r => [r.id, r]));
assert.equal(inputs.size, source.length, 'Repeated original id');
assert.equal(new Set(base.originals.map(r => r.sha256)).size, base.originals.length);
const cases = base.originals.map(ref => {
  const row = inputs.get(ref.id);
  assert(row, 'Missing capture ' + ref.id);
  assert.deepEqual(row.client, base.client, 'Client ' + ref.id);
  assert(row.client[3] >= 1080);
  assert.equal(digest(row.path), ref.sha256, 'Changed original ' + ref.id);
  return {id: ref.id, path: row.path, client: row.client, scene: ref.scene, tabs: ref.tabs};
});
if (prepare) {
  fs.writeFileSync(args[2], JSON.stringify(cases), {flag: 'wx'});
  console.log('Verified original inventory captures', cases.length);
  process.exit(0);
}
assert.equal(source.length, cases.length);
assert.equal(digest(args[1]), base.selectionSha256, 'Primary selection');
assert.equal(digest(args[3]), base.otherSelectionSha256, 'Alternate selection');
const expected = new Map(base.originals.map(r => [r.id, r]));
const report = {originals: cases.length, panel: 0, close: 0, category: 0, source: 0,
  active: 0, inactive: 0, matches: 0, alternateMatches: 0, maxEdgeError: 0, minInkClearance: Infinity};

for (const [index, file] of [args[2], args[4]].entries()) {
  const rows = fs.readFileSync(file, 'utf8').trimEnd().split(/\r?\n/).map(line => JSON.parse(line));
  assert.deepEqual(rows.map(r => r.id), source.map(r => r.id), 'Replay order');
  for (const {id, size, scene, inventory: inv, input_tabs: tabs} of rows) {
    const ref = expected.get(id);
    assert.deepEqual(size, base.client.slice(2), id);
    if (ref.scene) assert.equal(scene, ref.scene, id);
    for (const name of ['panel_input', 'bag_selected', 'controller_source_left', 'bag_confirmed', 'equipment_tab']) {
      if (name in ref.tabs) assert.equal(tabs[name], ref.tabs[name], id + '/' + name);
    }
    const panel = ref.panel || ref.runes;
    if (panel) assert.equal(inv.panel, panel, id + '/panel');
    if ('close' in ref) assert.equal(inv.close, ref.close, id + '/close');
    if (ref.inactive) assert(!inv.sockets, 'Inactive inventory ' + id);
    if (ref.runes) assert(inv.sockets, 'Socketables tab ' + id);
    if (index === 0) {
      report.panel += Number(Boolean(panel));
      report.close += Number('close' in ref);
      report.category += Number('bag_selected' in ref.tabs);
      report.source += Number('controller_source_left' in ref.tabs);
      report.active += Number(Boolean(ref.runes));
      report.inactive += Number(Boolean(ref.inactive));
    }
    const boxes = inv.rune_boxes, ink = inv.rune_ink;
    const {top, bottom} = base.firstRow;
    const columns = ref.runes && !index ? base.firstRow[ref.runes] : [];
    assert.equal(boxes.length, columns.length, id + '/rune count');
    assert.equal(ink.length, columns.length, id + '/painted count');
    if (index) report.alternateMatches += boxes.length;
    else report.matches += boxes.length;
    // Measured grid-line centres are independent of the symbol matcher.
    // The stroke centre is inset four reference pixels on each edge.
    const gap = Math.round(4 * size[1] / 1440);
    for (const [n, [l, r]] of columns.entries()) {
      const i = columns.length - 1 - n;
      const [x, y, w, h] = boxes[i];
      const [u, v, a, b] = ink[i];
      const error = Math.max(...[x - l, y - top, r - x - w, bottom - y - h].map(d => Math.abs(d - gap)));
      const clearance = Math.min(u - l, v - top, r - u - a, bottom - v - b);
      assert(error <= 1 && clearance >= 0, id + '/cell ' + n);
      assert(u < x && v < y && u + a > x + w && v + b > y + h, id + '/incomplete stroke ' + n);
      report.maxEdgeError = Math.max(report.maxEdgeError, error);
      report.minInkClearance = Math.min(report.minInkClearance, clearance);
    }
  }
}
console.log(JSON.stringify(report, null, 2));
