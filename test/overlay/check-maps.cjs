'use strict';
// node test/overlay/check-maps.cjs --prepare <verified originals.json> <new directory>
// node test/overlay/check-maps.cjs <directory> <pinned results> <HUD-only results>
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const baseline = require('../baselines/phase7-maps.json');
const read = file => fs.readFileSync(file, 'utf8');
const json = file => JSON.parse(read(file));
const lines = file => read(file).trim().split(/\r?\n/).map(JSON.parse);
const hash = data => createHash('sha256').update(data).digest('hex');
const digest = file => hash(fs.readFileSync(file));
const expected = new Map(Object.entries(baseline.scenes).flatMap(([scene, ids]) =>
  ids.map(id => [id, scene])));
const [input, pinned, hud] = process.argv.slice(2);
assert.equal(process.argv.length, 5, 'See usage in check-maps.cjs');
const prepare = input === '--prepare';
const originals = new Map();
if (prepare) {
  const list = json(pinned);
  for (const source of list) {
    assert(!originals.has(source.id), 'Repeated ID ' + source.id);
    originals.set(source.id, source);
  }
}
const sources = new Map();
const output = {};
for (const [group, ref] of Object.entries(baseline.groups)) {
  const manifest = prepare ? ref.ids.map(id => {
    const row = originals.get(id);
    assert(row, 'Missing reviewed original ' + id);
    const item = {id, path: row.path, client: row.client, scene: expected.get(id)};
    if (ref.noCard) item.global_candidate = !ref.noCard.includes(id);
    return item;
  }) : json(path.join(input, group + '.json'));
  assert.deepEqual(manifest.map(x => x.id), ref.ids, group);
  const inputs = manifest.map(({id, path: file, client, scene, global_candidate: card}) => {
    const sha = digest(file);
    assert(client[3] >= 1080, id);
    assert.equal(scene, expected.get(id), id);
    if (ref.noCard) assert.equal(card, !ref.noCard.includes(id), id);
    if (sources.has(id)) assert.equal(sources.get(id), sha, id);
    sources.set(id, sha);
    return [id, sha, client];
  });
  assert.equal(hash(JSON.stringify(inputs)), ref.inputSha256, 'Changed capture or client region in ' + group);
  let recording;
  if (ref.metadataSha256) {
    const file = path.resolve(path.dirname(manifest[0].path), '..', 'meta.jsonl');
    assert.equal(digest(file), ref.metadataSha256, 'Recording metadata changed');
    recording = lines(file).filter(r => ref.first <= r.frame_id && r.frame_id <= ref.last);
    assert.equal(recording.length, manifest.length);
    recording.forEach((r, n) => {
      assert.equal(r.frame_id, ref.first + n);
      assert.equal(r.window_gen, recording[0].window_gen);
      if (n) assert(r.timestamp_ms > recording[n - 1].timestamp_ms);
      assert.equal(path.resolve(manifest[n].path), path.resolve(path.dirname(file), 'frames', r.file));
    });
  }
  if (prepare) {
    output[group] = manifest;
    continue;
  }
  const runs = [pinned, hud].map(dir => lines(path.join(dir, group + '.jsonl')));
  for (const run of runs) assert.deepEqual(run.map(x => x.id), ref.ids, group);
  let reports = 0, hudShown = 0, cleared = 0, markers = 0;
  for (const [n, item] of manifest.entries()) {
    const {id, scene, client: [,, width, height]} = item;
    const [always, limited] = runs.map(rows => rows[n]);
    if (scene) assert.equal(always.scene, scene, id);
    assert.equal(always.scene, limited.scene, id);
    assert.deepEqual(always.size, [width, height], id);
    assert.deepEqual(limited.size, always.size, id);
    assert.deepEqual(always.global?.bounds, limited.global?.bounds, id);
    const isHud = always.scene === 'GameplayHud';
    const world = always.scene === 'WorldMap';
    if (isHud) hudShown++;
    for (const row of [always, limited]) {
      const m = row.map_detail;
      assert.equal(m.task, isHud || world ? 'Observe(' + row.scene + ')' : 'Clear', id);
      assert.equal(m.hud_only_allowed, isHud, id);
      assert.equal(m.pin_allowed, true, id);
      assert.equal(!!m.paint.badge, row === always || isHud, id);
      if (world) assert(row.whispers?.progress && row.whispers?.tree, id);
      if (recording) {
        assert.equal(row.sequence.frame_id, recording[n].frame_id, id);
        assert.equal(row.sequence.timestamp_ms, recording[n].timestamp_ms, id);
      } else assert.equal(row.sequence, null, id);
      if (m.paint.badge) {
        const [x,y,w,h] = m.paint.badge;
        assert(x >= 0 && y >= 0 && w > 0 && h > 0 && x+w <= width && y+h <= height, id);
        assert(m.paint.badge_ink > 0, id);
        for (const rail of row.global?.bounds || []) {
          if (!rail) continue;
          const [u,v,a,b] = rail;
          assert(x+w <= u || u+a <= x || y+h <= v || v+b <= y, 'Clock overlaps card on ' + id);
        }
      }
      if (ref.noCard) {
        assert.equal(row.global.candidate, item.global_candidate, id);
        assert.equal(!!row.global.bounds?.[0], item.global_candidate, id);
      }
      assert.equal(typeof m.verified_this_capture, 'boolean', id);
      if (!recording && m.locked_pose) assert(m.verified_this_capture, id);
      if (m.task === 'Clear' || !m.locked_pose) {
        assert(!m.verified_this_capture && !m.locked_pose, id);
        assert.equal(m.displayed, null, id);
        assert.equal(m.arrow, null, id);
        assert.equal(m.points.length, 0, id);
      }
      assert.equal(!!m.paint.arrow, !!m.arrow, id);
      if (m.paint.arrow) {
        assert(isHud && m.points.length === 0 && m.paint.arrow_ink > 0, id);
        const dy = m.paint.arrow[0][1] - m.arrow[0][1];
        assert(dy >= 0, id);
        assert.deepEqual(m.paint.arrow, m.arrow.map(([x,y]) => [x,y+dy]), id);
        if (m.paint.badge) {
          const [x,y,w,h] = m.paint.badge;
          const xs = m.paint.arrow.map(p => p[0]), ys = m.paint.arrow.map(p => p[1]);
          assert(Math.max(...xs) < x || Math.min(...xs) >= x+w ||
            Math.max(...ys) < y || Math.min(...ys) >= y+h, 'Arrow overlaps clock on ' + id);
        } else assert.equal(dy, 0, id);
      }
      assert.equal(m.paint.centers.length, m.points.length, id);
      assert(m.paint.centers.every(count => count > 0), id);
    }
    if (recording && n && !isHud && runs[1][n-1].scene === 'GameplayHud') {
      assert.equal(limited.map_detail.paint.previous_badge_ink, 0, 'Clock not cleared on ' + id);
      cleared++;
    }
    assert.deepEqual(always.map_detail.points, limited.map_detail.points, id);
    assert.deepEqual(always.map_detail.arrow, limited.map_detail.arrow, id);
    if (always.map_detail.arrow || always.map_detail.points.length) markers++;
    if (ref.reports?.includes(id)) {
      const report = always.map_detail.report;
      assert.equal(report?.checked_pixels, width*height, id);
      assert(report.edge_pixels > 0, id);
      assert.equal(report.history, recording ? Math.min(n+1,12) : 1, id);
      assert.equal(report.frame_id, report.submission_frame_id, id);
      assert(report.submission_id > 0, id);
      assert.equal(report.presentation, 'submitted', id);
      reports++;
    }
  }
  console.log(group, {rows:manifest.length, hudShown, cleared, reports, markers});
}
assert.equal(sources.size, new Set(sources.values()).size, 'Duplicate original under different IDs');
if (prepare) {
  fs.mkdirSync(hud);
  for (const [group, rows] of Object.entries(output)) {
    fs.writeFileSync(path.join(hud, group + '.json'), JSON.stringify(rows, null, 2) + '\n', {flag:'wx'});
  }
}
console.log({originals:sources.size, labelledScenes:expected.size});
