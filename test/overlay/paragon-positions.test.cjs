'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const {frames, runs} = require('../baselines/partial-paragon.json');
const {boards} = require('../../data/scene-paragon.json');
const {expectedCells} = require('./paragon-positions.cjs');

// Only catalogue cells and measured geometry from the registered originals.
// Rows/columns below are subsets of those guides, before rotation.
const sidebar = [1716, 295, 816, 770];
function projection(id, cells = [], clip = sidebar) {
  const fit = frames[id];
  return expectedCells(fit, [...fit.redRims, ...cells], boards.Barbarian[fit.board].cells,
    clip, fit.socketTooltip);
}

test('four guide and historical display digests are independent', () => {
  assert.equal(runs.length, 4);
  for (const key of ['guideSha256', 'referenceSha256']) {
    assert.equal(new Set(runs.map(run => run[key])).size, 4);
    for (const run of runs) assert.match(run[key], /^[0-9a-f]{64}$/);
  }
});

test('con_b100 hides the socket prompt interior and leaves partial rims unknown', () => {
  const visible = projection('con_b100', [[10, 10], [10, 11], [9, 9], [9, 11]]);
  for (const key of ['10,10', '10,11']) assert.equal(visible.has(key), false);
  for (const key of ['9,9', '9,11']) assert.equal(visible.get(key).active, null);
  assert.equal(visible.get('12,12').kind, 'Glyph');
  assert.equal(visible.get('12,12').active, true);
});

test('con_a184 distinguishes a clipped corner from its visible neighbour', () => {
  const visible = projection('con_a184', [[8, 7], [8, 8]]);
  assert.equal(visible.has('8,7'), false);
  assert.equal(visible.get('8,8').active, null);
});

test('live10 follows the measured three clockwise turns of the original cells', () => {
  const visible = projection('live10', [], [1660, 314, 870, 821]);
  assert.equal(visible.get('17,10').active, true);
  assert.equal(visible.has('10,3'), false);
});
