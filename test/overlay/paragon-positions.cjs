'use strict';
// Project a verified guide onto a grid measured from the original frame.
// No candidate position, pitch, label or tooltip defines an expected cell.
const assert = require('node:assert/strict');
const {frames} = require('../baselines/partial-paragon.json');
const SIDE = 21, SOCKET = 5, GATE = 6; // src/overlay/src/paragon.rs

function inside([l, t, w, h], x, y) {
  return x >= l && x < l + w && y >= t && y < t + h;
}

function touches(rect, x, y, radius) {
  if (!rect) return false;
  const [l, t, w, h] = rect;
  return x + radius >= l && x - radius < l + w && y + radius >= t && y - radius < t + h;
}

function ink(pitch, kind) {
  const stroke = Math.min(3.2, Math.max(1.4, pitch * 0.044));
  if (kind === 'Gate') return pitch * 0.475 + stroke * Math.SQRT1_2;
  return pitch * (kind === 'Glyph' ? 0.395 : 0.30) + stroke / 2;
}

function boardClip(scene, id) {
  const match = /^Paragon\(Field \{ clip: RectI \{ x: (\d+), y: (\d+), w: (\d+), h: (\d+) \}, full: (?:true|false) \}\)$/.exec(scene);
  assert.ok(match, id);
  return match.slice(1).map(Number);
}

function clearOfRings(rect, centers) {
  return centers.every(([x, y, pitch, kind]) => !touches(rect, x, y, ink(pitch, kind)));
}

// Only fresh replays report glyph text rectangles. Each name belongs below
// one socket, never on an adjacent node or in the status bar.
function checkGlyphLabels(id, {scene, display, centers}, guide) {
  const labels = display.glyph_labels ?? [];
  const sockets = new Set(centers.filter(c => c[3] === 'Glyph'));
  assert.equal(labels.length, sockets.size, id + ' glyph captions');
  if (!labels.length) return 0;
  const clip = boardClip(scene, id);
  const fit = frames[id];
  const names = guide.build.variants[guide.variant].paragon
    .filter(b => !fit || (b.id === fit.board && b.rotation === fit.rotation))
    .flatMap(b => b.glyphs.map(g => g.name));
  const occupied = display.labels.map(l => l.rect);
  if (display.tooltip) occupied.push(display.tooltip);
  for (const {rect, name, text_ink} of labels) {
    const [x, y, w, h] = rect;
    assert.ok(names.includes(name) && Number.isInteger(text_ink) && text_ink > 15, id + ' glyph text');
    assert.ok(rect.length === 4 && rect.every(Number.isInteger) && w > 0 && h > 0 &&
      inside(clip, x, y) && inside(clip, x + w - 1, y + h - 1), id + ' glyph bounds');
    assert.ok(occupied.every(([l, t, a, b]) => x + w <= l || l + a <= x || y + h <= t || t + b <= y),
      id + ' glyph overlaps a caption or tooltip');
    const socket = [...sockets].find(([cx, cy, pitch]) =>
      Math.abs(x + w / 2 - cx) <= 1 && y > cy && y + h / 2 < cy + pitch * 0.5);
    assert.ok(socket, id + ' detached glyph name');
    sockets.delete(socket);
    assert.ok(clearOfRings(rect, centers.filter(c => c !== socket)), id + ' glyph overlaps a neighbouring mark');
    assert.ok(w <= [...name].length * 16 + 4 && h <= 20, id + ' extra icon or badge area');
    occupied.push(rect);
  }
  return labels.length;
}

function expectedCells(fit, selected, cells, clip, tooltip) {
  const {origin, rotation, pitch} = fit;
  const red = new Set(fit.redRims.map(cell => cell.join(',')));
  const expected = new Map();
  assert.equal(cells.length, SIDE * SIDE);
  for (const [row, col] of selected) {
    const type = cells[row * SIDE + col];
    assert.ok(type, 'Selected cell missing from board');
    if (type === GATE) continue;
    let r = row, c = col;
    for (let i = 0; i < rotation; i++) [r, c] = [c, SIDE - 1 - r];
    const x = origin[0] + c * pitch, y = origin[1] + r * pitch;
    const kind = type === SOCKET ? 'Glyph' : 'Node';
    if (!inside(clip, x, y) || touches(tooltip, x, y, ink(pitch, kind))) continue;
    // A corner can expose less than half the rim. Allocation needs all
    // sixteen outer samples, and none may depend on the covered region.
    function rays(reach, offset) {
      let n = 0;
      for (let i = 0; i < 16; i++) {
        const a = (i + offset) * Math.PI / 8;
        if (inside(clip, x + Math.cos(a) * pitch * reach, y + Math.sin(a) * pitch * reach)) n++;
      }
      return n;
    }
    if (rays(0.49, 0) < 8) continue;
    const obscured = rays(0.52, 0.5) < 16 || touches(tooltip, x, y, pitch * 0.52);
    const active = obscured ? null : red.delete([row, col].join(','));
    const key = [r, c].join(',');
    assert.ok(!expected.has(key), 'Duplicate guide cell ' + key);
    expected.set(key, {x, y, kind, active});
  }
  assert.equal(red.size, 0, 'Unaccounted original red rim');
  return expected;
}

function checkPartial(id, old, current, guide, totals) {
  const fit = frames[id];
  if (!fit) return false;
  const clip = boardClip(old.scene, id);
  const {build, variant} = guide;
  const plan = build.variants[variant].paragon.find(b => b.id === fit.board && b.rotation === fit.rotation);
  const {display, centers} = current;
  const wanted = {...old.display};
  assert.equal(old.centers.length, 0, id);
  if (fit.socketTooltip) {
    // Only this caption had to move. Preserve its text, ink and size for
    // every guide, including those that should draw no route here.
    wanted.tooltip = fit.socketTooltip;
    const [x, y, w, h] = display.labels[0].rect;
    const [l, t, tw, th] = wanted.tooltip;
    assert.ok(Number.isInteger(x) && Number.isInteger(y) && inside(clip, x, y)
      && inside(clip, x + w - 1, y + h - 1), id);
    assert.ok(x + w <= l || x >= l + tw || y + h <= t || y >= t + th, id + ' covered title');
    const label = old.display.labels[0];
    wanted.labels = [{...label, rect:[x, y, ...label.rect.slice(2)]}];
  }
  if (!plan) {
    assert.deepEqual(current, {...old, display:wanted}, id);
    return true;
  }
  const definition = build.paragonBoards[fit.board];
  assert.equal(wanted.labels[0].name, definition.name + ' · 顺时针 ' + fit.rotation + ' 次', id);
  const expected = expectedCells(fit, plan.selected, definition.cells, clip, wanted.tooltip);
  assert.deepEqual(display, {...wanted, marks:expected.size, marked_boards:[definition.name]}, id);
  const {origin, pitch} = fit;
  totals.frames++;
  for (const center of centers) {
    const [x, y, p, kind, active] = center;
    assert.equal(center.length, 5, id);
    assert.ok([x, y, p].every(Number.isFinite) && inside(clip, x, y), id);
    const cell = [Math.round((y - origin[1]) / pitch), Math.round((x - origin[0]) / pitch)].join(',');
    const where = id + '/' + cell;
    const point = expected.get(cell);
    assert.ok(expected.delete(cell), where + ' outside guide, masked or repeated');
    assert.equal(kind, point.kind, where);
    assert.equal(active, point.active, where);
    const error = Math.max(Math.abs(x - point.x), Math.abs(y - point.y)), delta = Math.abs(p - pitch);
    assert.ok(error <= 3 && delta <= 0.5, where + ' center or pitch drift');
    const radius = ink(p, kind);
    assert.ok(!touches(wanted.tooltip, x, y, radius) &&
      !wanted.labels.some(label => touches(label.rect, x, y, radius)), where + ' covered mark');
    totals.maxAxisError = Math.max(totals.maxAxisError, error);
    totals.maxPitchError = Math.max(totals.maxPitchError, delta);
    totals[kind]++;
    if (active === null) totals.unknown++;
  }
  assert.equal(expected.size, 0, id + ' missing selected cells');
  return true;
}

module.exports = {checkPartial, checkGlyphLabels, clearOfRings, expectedCells};
