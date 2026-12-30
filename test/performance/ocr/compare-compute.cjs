'use strict';
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

// All times are integer microseconds, except medians of even-size sets.
const median = values => {
  assert(values.length && values.every(Number.isFinite));
  const a = values.toSorted((a, b) => a - b);
  return (a[(a.length - 1) >> 1] + a[a.length >> 1]) / 2;
};
const digest = value => createHash('sha256').update(JSON.stringify(value)).digest('hex');
const sum = values => values.reduce((n, v) => n + v, 0);
const lines = file => fs.readFileSync(file, 'utf8').trim().split(/\r?\n/).map(JSON.parse);

// Counts are derived from the original CPU task list, including any full
// pass, deferred rows and targeted retries. No inactive columns are counted.
function work(cards) {
  const batches = [0, 0, 0];
  let detectorRuns = 0, pixels = 0, positions = 0, values = 0;
  for (const {ocr_trace: t, bounds: [, , width, height]} of cards) {
    assert(width > 0 && height > 0 && width * height <= 1024 * 1024);
    assert.equal(t.model.detector_runs, 1 + Number(t.full_fallback));
    for (const [w, h] of t.full_fallback ? [t.detector_input, t.full_input] : [t.detector_input]) {
      assert(w >= 32 && w <= 544 && h >= 32 && h <= 1280 && !(w % 32 || h % 32));
      pixels += w * h;
      detectorRuns++;
    }
    for (const [n, w] of t.model.batches) {
      assert(n >= 1 && n <= 6 && w >= 320 && w <= 1280);
      positions += n * Math.floor(Math.ceil(w / 4) / 2);
      batches[n === 6 && w === 320 ? 0 : w <= 768 ? 1 : 2]++;
      values += 144 * n * w;
    }
  }
  assert(pixels && positions);
  return {batches, detectorRuns, pixels, positions, values: values + pixels * 3};
}

function checkCompute(meta, expected, strict) {
  const g = meta.gpu;
  assert.equal(g.backend, 'd3d11');
  assert(!g.failed && g.ready && !g.loading);
  assert.deepEqual(g.batches, expected.batches);
  assert.deepEqual(g.calls, g.batches);
  assert.equal(g.detectorRuns, expected.detectorRuns);
  assert.equal(g.positions, expected.positions);
  assert.equal(g.bytes, g.positions * 4);
  assert.equal(g.checkedValues, strict ? expected.values : 0);
  assert.equal(g.checkedPixels, strict ? expected.pixels : 0);
  assert.equal(g.checkedPositions, strict ? expected.positions : 0);
  assert.equal(g.dispatches, g.detectorRuns * 73 + sum(g.calls) * 42);
  assert(Number.isSafeInteger(g.tokenReadbacks) && g.tokenReadbacks > 0 &&
    g.tokenReadbacks <= sum(g.calls) && g.tokenReadbacks * 3 >= sum(g.calls));
}

function memory(report) {
  assert.deepEqual(report.columns, ['elapsedUs', 'localBytes', 'nonLocalBytes']);
  const rows = report.samples;
  assert(rows.length > 2 && rows.every(r => r.length === 3 && r.every(v => Number.isSafeInteger(v) && v >= 0)));
  const gaps = rows.slice(1).map(([time], i) => time - rows[i][0]);
  assert(gaps.every(v => v >= 0));
  function segment(index) {
    return {initial: rows[0][index], last: rows.at(-1)[index],
      maximum: rows.reduce((n, r) => Math.max(n, r[index]), 0)};
  }
  return {vendor: report.vendor, device: report.device, luid: report.luid,
    count: rows.length, medianGapUs: median(gaps), maxGapUs: gaps.reduce((a, b) => Math.max(a, b)),
    localBytes: segment(1), nonLocalBytes: segment(2)};
}

module.exports = function compare({dir, mode, sources, source, exe, json, sha, put, assets, primary,
  holdout, summary, inputs, execute, checkOriginals, normalize, stats, placement}) {
  const audit = mode === 'audit';
  const measure = mode === 'measure' || (audit && fs.existsSync(path.join(dir, 'timings.json')));
  const save = (name, data) => {
    const file = path.join(dir, name);
    if (audit) assert.deepEqual(json(file), data, name);
    else put(file, data);
    return file;
  };
  const stable = sources && require('../equipment-originals.cjs')(inputs, sources).stable;
  const suite = stable && {manifest: save('stable.json', stable), cases: stable, standalone: true};
  const fallback = path.join(dir, 'fallback-models');
  for (const name of ['tiny_det.onnx', 'tiny_rec.onnx', 'tiny_dict.txt']) {
    assert.equal(sha(path.join(fallback, name)), summary.models[name]);
  }
  const libraries = {};
  for (const runtime of ['cpu', 'dml', 'compute']) {
    const files = ['onnxruntime.dll', 'onnxruntime_providers_shared.dll'];
    if (runtime === 'dml') files.push('DirectML.dll');
    libraries[runtime] = files.map(f => sha(path.join(dir, runtime, f)));
  }
  assert.deepEqual(libraries.cpu, libraries.compute);
  for (const name of ['tiny_det_gpu.bin', 'tiny_rec_gpu.bin']) summary.models[name] = sha(path.join(assets, name));
  const identity = {executables: {api24: sha(exe('dml')), api31: sha(exe('compute'))},
    selection: summary.selection, models: summary.models, libraries, sources: sources ? sha(sources) : null};
  save('identity.json', identity);

  const references = new Map();
  const profile = (label, runtime, provider, group, {strict = false, watch = false, missing = false, first} = {}) => {
    const folder = path.join(dir, label);
    const probe = path.join(folder, 'probe');
    const log = execute(runtime, provider, strict, folder, false, group, watch, missing ? fallback : assets);
    assert.match(log, /test result: ok\. 1 passed; 0 failed/);
    const frames = lines(path.join(folder, 'results.jsonl'));
    assert.equal(frames.length, group.cases.length);
    for (const [i, item] of group.cases.entries()) {
      assert.equal(frames[i].id, item.id);
      assert.deepEqual(frames[i].size, item.client.slice(2));
    }
    if (group.approved) checkOriginals(frames, group);
    const actual = normalize(frames);
    if (!references.has(group) && first === undefined) {
      assert.equal(provider, 'cpu');
      references.set(group, actual);
    }
    const reference = first === undefined ? references.get(group) : [references.get(primary)[first]];
    for (const [i, frame] of actual.entries()) assert.deepEqual(frame, reference[i], label + ' / ' + frame.id);
    const cards = frames.flatMap(r => r.equipment ?? []);
    const expected = work(cards);
    const meta = json(path.join(probe, 'session.json'));
    assert.equal(meta.profile, strict);
    assert.equal(meta.mode, provider);
    assert.equal(meta.api, runtime === 'compute' ? 31 : 24);
    assert.equal(meta.fallback, null);
    assert(Number.isSafeInteger(meta.startup_us) && meta.startup_us > 0);
    const g = meta.gpu;
    // Historical measurements predate the separate detector payload counter.
    // A fresh run must always provide it, including when the CPU did all work.
    if (!audit || Object.hasOwn(g, 'probabilityBytes')) {
      assert(Number.isSafeInteger(g.probabilityBytes) && g.probabilityBytes >= 0, label);
      if (runtime === 'dml') {
        assert.equal(g.probabilityBytes, g.detectorRuns * 544 * 1280 * 4, label);
      } else if (g.detectorRuns === 0 || g.detectorRuns === expected.detectorRuns) {
        assert.equal(g.probabilityBytes, g.detectorRuns ? expected.pixels * 4 : 0, label);
      } else {
        assert(g.probabilityBytes > 0 && g.probabilityBytes <= expected.pixels * 4, label);
      }
    }
    const row = {label, provider, runtime, digest: digest(actual), originals: frames.length,
      cards: cards.length, lines: sum(cards.map(c => c.rows.length)), expected, gpu: g};
    if (missing) {
      assert(g.failed && !g.ready && !g.loading, 'missing weights did not fail closed');
      assert.equal(g.positions + g.detectorRuns, 0);
    } else if (provider === 'cpu') {
      assert.equal(g.positions + g.detectorRuns, 0);
      assert(!g.failed && !g.ready && !g.loading);
    } else if (runtime === 'dml') {
      assert(!g.failed && g.ready);
      assert.equal(g.detectorRuns, expected.detectorRuns);
      assert.deepEqual(g.batches, expected.batches);
      assert.equal(g.positions, expected.positions);
      if (strict) {
        assert.equal(g.checkedPixels, expected.pixels);
        assert.equal(g.checkedPositions, expected.positions);
        const names = ['gpuDetect','gpu320','gpu768','gpu1280'];
        const counts = [g.detectorRuns, ...g.calls];
        for (const [i, name] of names.entries()) {
          assert.deepEqual(Object.keys(placement(probe, name, 'Dml', counts[i])), ['DmlExecutionProvider']);
        }
      }
    } else if (provider === 'prepared' || provider === 'full-gpu') {
      checkCompute(meta, expected, strict);
    } else {
      assert(g.ready && !g.failed && g.detectorRuns > 0 && g.detectorRuns <= expected.detectorRuns);
      assert(g.positions > 0 && g.positions <= expected.positions);
    }
    if (strict) {
      assert.equal(meta.dxgi.length, cards.length + 2);
      row.afterReads = meta.dxgi[0].map(({index, vendor, device}) => {
        const bytes = meta.dxgi.map(s => s.find(a => a.index === index && a.vendor === vendor && a.device === device)?.local);
        return {index, vendor, device, maximum: bytes.every(Number.isFinite) ? Math.max(...bytes) : null};
      });
    } else {
      assert.deepEqual(meta.dxgi, []);
      const files = ['session.json'];
      if (watch) {
        files.push('residency.json');
        row.residency = memory(json(path.join(probe, 'residency.json')));
      }
      assert.deepEqual(fs.readdirSync(probe).sort(), files.sort());
    }
    if (!watch && !strict) {
      const reads = cards.map(c => c.read_us);
      assert(reads.every(t => Number.isSafeInteger(t) && t > 0));
      row.startupUs = meta.startup_us;
      row.firstUs = reads[0];
      row.combinedUs = row.startupUs + row.firstUs;
      row.allUs = sum(reads);
      row.perCardUs = reads;
      if (cards.length > 1) {
        row.residentUs = stats(reads.slice(1));
        row.detectorUs = stats(cards.slice(1).map(c => c.ocr_trace.model.detection_us));
        row.recognizerUs = stats(cards.slice(1).map(c => c.ocr_trace.model.recognition_us));
      }
    }
    console.log(label, row.originals, row.cards, row.lines, row.residentUs?.p50 ?? '-');
    return row;
  };
  const diagnostics = [];
  for (const [name, group] of [['main',primary],['holdout',holdout],['stable',suite]]) {
    if (!group) continue;
    diagnostics.push(profile(name+'-reference', 'cpu', 'cpu', group));
    if (group === primary) diagnostics.push(profile(name+'-directml', 'dml', 'full-gpu', group, {strict:true}));
    diagnostics.push(profile(name+'-compute','compute','full-gpu',group,{strict:true}));
  }
  diagnostics.push(profile('missing-weights','compute','automatic',primary,{missing:true}));
  const variants = {
    cpu:['cpu','cpu'], directml:['dml','prepared'], compute:['compute','prepared'],
    preparing:['compute','just-started'], deferred:['compute','automatic'],
  };
  for (const name of ['cpu','directml','compute']) {
    diagnostics.push(profile('residency-'+name,...variants[name],primary,{watch:true}));
  }
  const monitors = diagnostics.filter(d => d.residency);
  for (const {residency} of monitors) {
    assert.deepEqual(residency.luid, monitors[0].residency.luid);
    assert(residency.localBytes.maximum > 0);
  }
  save('verification.json', diagnostics);
  if (!measure) return;
  // Independent launches, mirrored order and no preview inference. Rotate
  // the first image separately from ordinary steady-state measurements.
  const orders = [Object.keys(variants), ['preparing','compute','cpu','deferred','directml']];
  const sequence = orders.flatMap(a => [...a, ...a.toReversed()]);
  const timings = sequence.map((name, i) => ({name, ...profile('round-'+i,...variants[name],primary)}));
  const first = primary.cases.map((item,i) => {
    const group = {...primary, cases:[item], manifest:save('input-'+i+'.json',[item])};
    const names = ['cpu','directml','compute'];
    const order = [...names.slice(i%3),...names.slice(0,i%3)];
    if (i%2) order.reverse();
    const row = {id:item.id};
    for (const name of order) {
      const r = profile('first-'+i+'-'+name,...variants[name],group,{first:i});
      row[name] = {startupUs:r.startupUs, firstUs:r.firstUs, combinedUs:r.combinedUs, digest:r.digest};
    }
    return row;
  });
  const summaryUs = {};
  for (const name of Object.keys(variants)) {
    const rows = timings.filter(t => t.name === name);
    assert.equal(rows.length, 4);
    const mid = f => median(rows.map(f));
    summaryUs[name] = {startup:mid(r => r.startupUs), first:mid(r => r.firstUs), combined:mid(r => r.combinedUs),
      p50:mid(r => r.residentUs.p50), p95:mid(r => r.residentUs.p95), total:mid(r => r.allUs),
      detector:mid(r => r.detectorUs.p50), recognizer:mid(r => r.recognizerUs.p50),
      perCard:rows[0].perCardUs.map((_,i) => mid(r => r.perCardUs[i]))};
    if (first[0][name]) summaryUs[name].rotated = {first:median(first.map(r => r[name].firstUs)),
      combined:median(first.map(r => r[name].combinedUs))};
  }
  save('timings.json', {timings, first, summaryUs});
  console.table(Object.entries(summaryUs).map(([name,{perCard, rotated, ...metrics}]) => ({name,...metrics})));
};
