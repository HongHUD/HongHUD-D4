'use strict';
// Test-OcrProviders.ps1 verifies all native libraries before a run.
// The read-only audit only parses a completed measurement, never loads a DLL.
const assert = require('node:assert/strict');
const {spawnSync} = require('node:child_process');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const [dir, originals, selection, mode, extra, sources] = process.argv.slice(2);
const compute = extra === '--compute';
assert(!extra || extra === '--native' || compute);
assert(['verify','measure','audit'].includes(mode));
const audit = mode === 'audit';
const json = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const put = (file, value) => fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n', {flag:'wx'});
const source = path.join(dir, 'source');
const pins = json(path.join(source, 'test/baselines/phase4-affixes.json'));
const suite = json(path.join(source, 'test/baselines/phase8-replay.json')).sets.all;
const inputs = json(originals);
assert.equal(inputs.length, suite.frames);
assert.equal(createHash('sha256').update(JSON.stringify(inputs.map(({path, ...rest}) => rest))).digest('hex'),
  suite.manifest, 'Unknown original order, client metadata or labels');
assert.equal(sha(selection), pins.selectionSha256, 'Expected the original guide revision');
function reviewed(selected, standalone) {
  const approved = new Map(selected.map(r => [r.id, r]));
  assert.equal(approved.size, selected.length, 'Duplicate baseline id');
  assert.equal(new Set(selected.map(r => r.sha256)).size, selected.length, 'Duplicate original');
  const cases = inputs.filter(r => approved.has(r.id)).map(({id, path:file, client}) => {
    const ref = approved.get(id);
    assert(ref.batch && ['identical','client','live'].includes(ref.source), 'Review source for ' + id);
    assert(client[3] >= 1080 && path.isAbsolute(file));
    assert.deepEqual(client, ref.client, id);
    assert.equal(sha(file), ref.sha256, id);
    const item = {id, path:file, client};
    if (standalone) {
      for (const key of ['bullet_rows','marker_rows']) if (ref[key]) item[key] = ref[key];
    }
    return item;
  });
  assert.equal(new Set(cases.map(r => r.id)).size, approved.size);
  assert.equal(cases.length, approved.size);
  assert(cases.length > 1);
  const manifest = path.join(dir,standalone ? 'holdout.json' : 'guide.json');
  if (audit) assert.deepEqual(json(manifest), cases);
  else put(manifest, cases);
  return {manifest, cases, approved, standalone};
}
const primary = reviewed(pins.originals.filter(r => r.targets && !r.exclude), false);
const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^D4_/i.test(key)));
const exe = runtime => path.join(dir, runtime, 'replay.exe');
assert.equal(sha(exe('dml')), sha(exe('cpu')), 'Paired processes need identical code');
const assets = path.join(source, 'data/assets/ocr');
const summary = {
  originals:primary.cases.length, executable:sha(exe('cpu')), selection:sha(selection),
  models:Object.fromEntries(['tiny_det.onnx','tiny_rec.onnx','tiny_dict.txt'].map(f=>[f,sha(path.join(assets,f))])),
  diagnostics:[], timings:[],
};

// Preserve read-only audits of recordings from before the fixed-capacity graphs.
const native = compute || extra === '--native' || (audit && fs.existsSync(path.join(assets,'tiny_rec_320.onnx')));
// Historical logs predate the shared-device loader. Preserve their exact
// schema and process order for read-only audits.
const shared = native && (compute || !audit || typeof json(path.join(dir,'package/probe/session.json')).gpu.ready === 'boolean');
const gpuDetector = native && fs.existsSync(path.join(assets,'tiny_det_gpu.onnx'));
if (gpuDetector) summary.models['tiny_det_gpu.onnx'] = sha(path.join(assets,'tiny_det_gpu.onnx'));
const capacities = [320,768,1280];
const holdout = native && reviewed(pins.originals.filter(r => !r.targets && !r.exclude), true);
if (native) {
  for (const cap of capacities) {
    const file = 'tiny_rec_' + cap + '.onnx';
    summary.models[file] = sha(path.join(assets,file));
  }
}

function placement(probe, model, expected, expectedRuns) {
  const files = fs.readdirSync(probe).filter(name => name.startsWith(model + '_') && name.endsWith('.json'));
  assert.equal(files.length, 1, model + ' profile count');
  const calls = {};
  const events = json(path.join(probe,files[0]));
  if (expectedRuns !== undefined) {
    const runs = events.filter(e=>e.cat==='Session' && e.name==='model_run');
    assert.equal(runs.length,expectedRuns,model+' execution count');
    const active = events.filter(e=>e.cat==='Node' && e.args?.provider===expected+'ExecutionProvider'
      && !/^Memcpy/.test(e.args.op_name));
    for (const r of runs) assert(active.some(e=>e.ts>=r.ts && e.ts<r.ts+r.dur),
      model+' invocation with no compute on the requested provider');
  }
  for (const {cat, args} of events) {
    if (cat !== 'Node' || !args?.provider || /^Memcpy/.test(args.op_name)) continue;
    calls[args.provider] = (calls[args.provider] ?? 0) + 1;
  }
  assert(calls[expected + 'ExecutionProvider'] > 0, model + ' ran no compute on ' + expected);
  return calls;
}

// Only discard measured durations. A future field such as a timeout or
// a recorded event timestamp must remain part of the comparison.
const durations = new Set(['wall_us', 'comparison_us', 'read_us', 'special_us', 'us',
  'first_detector_ms', 'detection_us', 'recognition_us', 'sampling_us', 'decoding_us',
  'fallback_detection_us', 'fallback_recognition_us', 'loss_sign_us', 'multiplier_us']);
function normalize(x) {
  if (Array.isArray(x)) return x.map(normalize);
  if (x === null || typeof x !== 'object') return x;
  // Keep every line, rectangle, target, trait, row mark and observed page.
  return Object.fromEntries(Object.entries(x).filter(([k]) => !durations.has(k))
    .map(([k,v]) => [k,normalize(v)]));
}
const percentile = (arr, q) => [...arr].sort((a,b) => a-b)[Math.ceil(arr.length*q) - 1];
function stats(arr) {
  assert(arr.length > 0 && arr.every(v => Number.isSafeInteger(v) && v > 0), 'Missing OCR time');
  return {count:arr.length,p50:percentile(arr,.5),p95:percentile(arr,.95)};
}

function execute(runtime, provider, profile, dest, expectedFailure, {manifest, standalone}, watch = false, weights = assets) {
  const file = path.join(dest, 'process.log');
  if (audit) return fs.readFileSync(file, 'utf8');
  fs.mkdirSync(dest);
  const results = path.join(dest, 'results.jsonl');
  const probe = path.join(dest, 'probe');
  const result = spawnSync(exe(runtime), [
    '--ignored','--exact','capture::vision::tests::real_frames::replay','--test-threads=1','--nocapture',
  ], {
    env:{...env, D4_REAL_FRAMES:manifest,D4_REAL_RESULTS:results,D4_REAL_COMPARE_CPU:'1',
      D4_REAL_OCR:weights,...(watch ? {D4_OCR_WATCH:'1'} : {}),...(standalone ? {} : {D4_REAL_AFFIX_GUIDE:selection}),D4_REAL_OCR_TRACE:'1',
      D4_OCR_PROVIDER:provider,D4_OCR_PROBE:probe,...(profile ? {D4_OCR_PROFILE:'1'} : {})},
    cwd:path.join(source,'src/overlay'), encoding:'utf8', windowsHide:true, timeout:compute ? 900000 : 300000, maxBuffer:16*1024*1024,
  });
  if (result.error) throw result.error;
  const log = result.stdout + '\n' + result.stderr;
  fs.writeFileSync(file,log,{flag:'wx'});
  if (expectedFailure) assert.notEqual(result.status, 0);
  else assert.equal(result.status, 0, 'Failed replay: ' + dest);
  return log;
}

function checkOriginals(frames, {cases, approved, standalone}) {
  assert.deepEqual(frames.map(r=>r.id), cases.map(r=>r.id));
  for (const frame of frames) {
    const ref = approved.get(frame.id);
    assert.deepEqual(frame.size, ref.client.slice(2));
    if (!standalone) assert.equal(frame.equipment.length, ref.cards, frame.id);
    for (const card of frame.equipment) {
      if (!standalone) assert.deepEqual(card.applied?.views.map(v=>v.target_index),ref.targets,frame.id);
      assert(Number.isSafeInteger(card.read_us) && card.read_us > 0);
    }
    const contains = ([a,b,w,h], x, y) => x>=a && x<a+w && y>=b && y<b+h;
    const rowAt = (x, y) => {
      const hits = frame.equipment.flatMap(card => card.rows
        .filter(row => contains(row.rect, x, y)).map(row => ({row, card})));
      assert.equal(hits.length, 1, frame.id);
      return hits[0];
    };
    for (const [x, y, wanted] of ref.readings ?? []) {
      const {row} = rowAt(x, y);
      const text = row.ordinary ? row.text.replace(/^。/,'') : row.text;
      assert.equal(text.replace(/\s/g,'').replace(/^[×X]/,'x'),wanted,frame.id);
    }
    for (const [x, y, wanted] of ref.bullet_rows ?? []) {
      assert.equal(rowAt(x, y).row.ordinary, wanted, frame.id);
    }
    for (const [x, y, wanted] of ref.stat_rows ?? []) {
      for (const view of rowAt(x, y).card.applied.views) {
        const hits = view.stats.flatMap(([, , rect], i) => contains(rect, x, y) ? [view.stat_targets[i]] : []);
        assert.deepEqual(hits, [wanted], frame.id);
      }
    }
  }
}

if (compute) {
  require('./compare-compute.cjs')({dir, mode, sources, source, exe, json, sha, put, assets,
    primary, holdout, summary, inputs, execute, checkOriginals, normalize, stats, placement});
  return;
}

const references = new Map();
const pairedReads = {'cpu-aligned':[], dml:[]};
const nativeReads = new Map();
function checkNative(meta, row, cards, probe) {
  const fixed = ['native','native-both','prepared','full-gpu'].includes(row.provider);
  const attempts = cards.flatMap(c=>c.ocr_trace.model.batches);
  const split = Array.isArray(meta.gpu.calls);
  const expected = [0,0,0];
  const dispatches = [0,0,0];
  let positions = 0;
  for (const [n,w] of attempts) {
    assert(n>=1 && n<=6 && w>=320);
    if (w > 1280) continue;
    const index = n===6 && w===320 ? 0 : w<=768 ? 1 : 2;
    expected[index]++;
    dispatches[index] += split && index===2 ? Math.ceil(n/2) : 1;
    positions += n * Math.floor(Math.ceil(w/4)/2);
  }
  const gpu = meta.gpu;
  if (gpuDetector) {
    const shapes = cards.flatMap(({ocr_trace: trace}) => {
      assert.equal(trace.model.detector_runs,trace.full_fallback ? 2 : 1);
      return trace.full_fallback ? [trace.detector_input,trace.full_input] : [trace.detector_input];
    });
    const eligible = shapes.filter(([w,h])=> w>0 && w<=544 && h>0 && h<=1280 && !(w%32 || h%32));
    const pixels = eligible.reduce((s,[w,h])=>s+w*h,0);
    const complete = ['full-gpu','prepared'].includes(row.provider);
    const live = ['automatic','just-started'].includes(row.provider) && row.runtime === 'dml';
    assert.equal(gpu.checkedPixels, complete && meta.profile ? pixels : 0);
    if (complete) {
      assert.equal(gpu.detectorRuns,eligible.length,'missed eligible detection');
      if (meta.profile) {
        row.gpuDetector = placement(probe,'gpuDetect','Dml',eligible.length);
        assert.deepEqual(Object.keys(row.gpuDetector),['DmlExecutionProvider']);
      }
    } else if (live) {
      assert(Number.isInteger(gpu.detectorRuns) && gpu.detectorRuns>=0 && gpu.detectorRuns<=eligible.length);
      if (gpu.positions>0) assert(gpu.detectorRuns>0,'GPU recognition with no GPU detection');
    } else assert.equal(gpu.detectorRuns,0);
  }
  assert.equal(gpu.batches.length, capacities.length);
  const failed = shared ? gpu.failed : gpu.failed.some(Boolean);
  const ready = shared ? gpu.ready : gpu.ready.some(Boolean);
  assert.equal(typeof ready, 'boolean');
  assert.equal(typeof failed, 'boolean');
  if (shared) {
    assert.equal(typeof gpu.loading,'boolean');
    assert(Number(ready) + Number(failed) + Number(gpu.loading) <= 1);
  }
  assert.equal(gpu.checkedPositions, fixed && meta.profile ? positions : 0);
  if (row.provider === 'automatic' && row.runtime === 'cpu') {
    assert(failed && !ready, 'Missing runtime was never exercised');
  } else if (fixed || ['automatic','just-started'].includes(row.provider)) {
    assert(!failed, 'GPU session failed');
    if (fixed || gpu.positions) assert(ready);
  }
  const calls = split ? gpu.calls : gpu.batches;
  assert.equal(calls.length,3);
  if (fixed) assert.deepEqual(calls,dispatches,'missing GPU dispatch');
  else if (gpuDetector) {
    for (const [i,count] of calls.entries()) {
      assert(Number.isSafeInteger(count) && count >= gpu.batches[i] && count <= dispatches[i]);
      if (i < 2) assert.equal(count,gpu.batches[i]);
    }
  }
  assert.equal(gpu.bytes,calls.reduce((sum,count,i)=>
    sum+count*(split && i===2 ? 2 : 6)*(capacities[i]/8)*4,0));
  if (fixed) {
    assert.deepEqual(gpu.batches,expected,'skipped GPU work or shape mismatch');
    assert.equal(gpu.positions,positions);
    if (meta.profile) {
      row.buckets = capacities.map((cap,i) => {
        const calls = placement(probe,'gpu'+cap,'Dml',gpuDetector ? dispatches[i] : undefined);
        assert.deepEqual(Object.keys(calls),['DmlExecutionProvider']);
        return calls;
      });
    }
  } else if (['automatic','just-started'].includes(row.provider) && row.runtime === 'dml') {
    assert(gpu.batches.every((n,i)=>Number.isInteger(n) && n>=0 && n<=expected[i]));
    assert(gpu.positions >= 0 && gpu.positions <= positions);
    if (!gpu.positions) console.warn('No completed GPU batch during this short replay:',row.label);
  } else {
    assert.deepEqual(gpu.batches,[0,0,0]);
    assert.equal(gpu.positions,0);
  }
  row.gpu = gpu;
}
function replay(runtime, provider, profile, label, expectedFailure = false, group = primary) {
  const dest = path.join(dir, label);
  const results = path.join(dest, 'results.jsonl');
  const probe = path.join(dest, 'probe');
  const log = execute(runtime, provider, profile, dest, expectedFailure, group);
  if (expectedFailure) {
    assert.match(log, /0 passed; 1 failed/);
    assert.match(log, /DirectML is not supported in this build/);
    assert(!fs.existsSync(path.join(probe,'session.json')));
    summary.strictMissingProviderRejected = true;
    return;
  }
  assert.match(log, /1 passed; 0 failed/);
  const meta = json(path.join(probe,'session.json'));
  assert.equal(meta.api, 24);
  assert.equal(meta.mode, provider);
  assert.equal(meta.profile, profile);
  if (provider === 'prefer-dml') assert.match(meta.fallback, /DirectML is not supported in this build/);
  else assert.equal(meta.fallback, null);
  const frames = fs.readFileSync(results,'utf8').trim().split(/\r?\n/).map(JSON.parse);
  checkOriginals(frames, group);
  const stable = normalize(frames);
  if (!references.has(group)) {
    assert.equal(runtime,'cpu');
    references.set(group,stable);
  }
  const reference = references.get(group);
  for (const [i,r] of stable.entries()) assert.deepEqual(r,reference[i],label + ' changed ' + r.id);
  const cards = frames.flatMap(r=>r.equipment);
  const row = {label,runtime,provider,cards:cards.length,rows:cards.reduce((n,c)=>n+c.rows.length,0),
    digest:createHash('sha256').update(JSON.stringify(stable)).digest('hex')};
  if (native) checkNative(meta, row, cards, probe);
  if (profile) {
    const both = provider === 'dml';
    const detectorRole = provider === 'full-gpu' ? 'cpuDetectorReference' :
      gpuDetector && provider === 'automatic' ? 'cpuDetectorFallback' : 'detector';
    row[detectorRole] = placement(probe, 'det', both || provider === 'dml-detector' || provider === 'native-both' ? 'Dml' : 'CPU');
    // In strict fixed-graph profiling, rec is the independent token reference.
    // In the automatic path it reports only work completed by the CPU.
    const role = meta.gpu?.checkedPositions ? 'cpuReference' :
      provider === 'automatic' && meta.gpu?.ready ? 'cpuFallback' : 'recognizer';
    row[role] = placement(probe, 'rec', both || provider === 'dml-recognizer' ? 'Dml' : 'CPU');
    assert.equal(meta.dxgi.length, cards.length + 2);
    row.memory = meta.dxgi[0].map(({index,vendor,device})=>{
      const group = meta.dxgi.map(sample => sample.find(v=>v.index===index && v.vendor===vendor && v.device===device));
      const measured = group.every(s=>Number.isFinite(s?.local));
      return {index,vendor,device,localBytes:measured ? {initial:group[0].local,loaded:group[1].local,
        maxSample:Math.max(...group.map(s=>s.local)),last:group.at(-1).local} : null};
    });
    summary.diagnostics.push(row);
  } else {
    assert.deepEqual(meta.dxgi,[]);
    assert.deepEqual(fs.readdirSync(probe),['session.json']);
    assert(Number.isSafeInteger(meta.startup_us) && meta.startup_us > 0);
    row.startupUs = meta.startup_us;
    row.firstCropUs = cards[0].read_us;
    row.residentUs = stats(cards.slice(1).map(c=>c.read_us));
    row.allCropsUs = cards.reduce((t,c)=>t+c.read_us,0);
    row.residentDetectorUs = stats(cards.slice(1).map(c=>c.ocr_trace.model.detection_us));
    row.residentRecognizerUs = stats(cards.slice(1).map(c=>c.ocr_trace.model.recognition_us));
    summary.timings.push(row);
    const reads = cards.slice(1).map(c=>c.read_us);
    if (native) {
      const key = runtime === 'cpu' ? 'package' : provider;
      if (!nativeReads.has(key)) nativeReads.set(key, []);
      nativeReads.get(key).push(reads);
    } else if (runtime === 'dml') pairedReads[provider].push(reads);
  }
  if (!audit) console.log(JSON.stringify(row));
}

// Only compare medium/long runs when both models demonstrably ran on the
// requested provider, including the mixed detector/recognizer checks.
replay('cpu','dml',false,'unsupported',true);
replay('cpu','cpu',true,'package');
replay('cpu','prefer-dml',true,'fallback');
for (const provider of ['cpu','cpu-aligned','dml','dml-detector','dml-recognizer']) {
  replay('dml',provider,true,'profile-'+provider);
}
if (native) {
  replay('cpu','automatic',true,'no-gpu');
  replay('dml','automatic',true,'profile-automatic');
  replay('dml','native',true,'profile-native');
  if (gpuDetector) replay('dml','full-gpu',true,'profile-full-gpu');
  replay('dml','native-both',true,'profile-native-both');
  replay('cpu','cpu',true,'holdout-reference',false,holdout);
  replay('dml','native',true,'holdout-native',false,holdout);
  if (gpuDetector) replay('dml','full-gpu',true,'holdout-full-gpu',false,holdout);
  replay('dml','automatic',true,'holdout-automatic',false,holdout);
}
function checkOrWrite(file) {
  const output = path.join(dir, file);
  if (audit) assert.deepEqual(json(output), summary, 'Archive mismatch: ' + file);
  else put(output, summary);
}
checkOrWrite('diagnostics.json');
if (native && mode !== 'verify') {
  // Four independent launches per arm. Reverse both orders so that every
  // provider has the same mean position in the sequence. No warm-up images.
  const orders = [
    ['package','cpu-aligned','dml','native','native-both','automatic', ...(shared ? ['prepared'] : []), 'cpu'],
    ['native-both','cpu', ...(shared ? ['prepared'] : []), 'native','automatic','dml','package','cpu-aligned'],
  ];
  if (gpuDetector) {
    orders[0].splice(3,0,'full-gpu','just-started');
    orders[1].splice(6,0,'just-started','full-gpu');
  }
  const runs = orders.flatMap(order => [...order, ...order.toReversed()]);
  runs.forEach((name,i)=>replay(name === 'package' ? 'cpu' : 'dml',
    name === 'package' ? 'cpu' : name, false, 'round-'+i));
  const active = summary.timings.filter(t=>['automatic','just-started'].includes(t.provider));
  assert(active.every(t=>t.gpu.positions > 0), 'No GPU work in one or more automatic timing runs');
  if (shared) summary.firstInputs = firstInputs();
  checkOrWrite('measurements.json');
  const medianMs = a => {
    assert.equal(a.length,4);
    const sorted = a.toSorted((a,b)=>a-b);
    return (sorted[1]+sorted[2])/2000;
  };
  const byCard = name => nativeReads.get(name)[0].map((_,i)=>medianMs(nativeReads.get(name).map(r=>r[i])));
  const base = byCard('package');
  const stats = [...nativeReads.keys()].map(name=>{
    const t = summary.timings.filter(r=>(r.runtime === 'cpu' ? 'package' : r.provider) === name);
    const median = fn => medianMs(t.map(fn));
    const diffs = byCard(name).map((n,i)=>n-base[i]);
    return {name, startupMs:median(r=>r.startupUs), firstMs:median(r=>r.firstCropUs),
      readyAndFirstMs:median(r=>r.startupUs+r.firstCropUs),
      p50Ms:median(r=>r.residentUs.p50),p95Ms:median(r=>r.residentUs.p95),
      detectorMs:median(r=>r.residentDetectorUs.p50),recognizerMs:median(r=>r.residentRecognizerUs.p50),
      allReadMs:median(r=>r.allCropsUs),fasterThanPackage:diffs.filter(v=>v<0).length,
      gpuDetections:t.map(r=>r.gpu.detectorRuns), fixedGraphBatches:t.map(r=>r.gpu.batches.reduce((a,b)=>a+b,0))};
  });
  console.log(JSON.stringify(stats,null,2));
} else if (mode !== 'verify') {
  // Compare the same runtime and memory-pattern policy in mirrored rounds.
  // Package runs use a different DLL and are reported separately.
  const order = ['cpu-aligned','dml','dml','cpu-aligned','dml','cpu-aligned','cpu-aligned','dml'];
  replay('cpu','cpu',false,'package-before');
  order.forEach((v,i) => replay('dml',v,false,'paired-'+i));
  replay('cpu','cpu',false,'package-after');
  checkOrWrite('measurements.json');
  // Each row is a fresh process. Do not pool the repeated reads across runs.
  const medianMs = values => {
    values.sort((a,b) => a-b);
    const mid = values.length / 2;
    return (values[mid-1] + values[mid]) / 2000;
  };
  const runs = ['cpu-aligned', 'dml', 'cpu'].map(provider => {
    const rows = summary.timings.filter(r => r.provider === provider);
    assert.equal(rows.length, provider === 'cpu' ? 2 : 4);
    return {
      provider, processes:rows.length, cardsPerProcess:rows[0].cards,
      startupMs:medianMs(rows.map(r=>r.startupUs)), firstCropMs:medianMs(rows.map(r=>r.firstCropUs)),
      residentP50Ms:medianMs(rows.map(r=>r.residentUs.p50)),
      residentP95Ms:medianMs(rows.map(r=>r.residentUs.p95)),
    };
  });
  // Compare the same card across all four processes per provider. Output
  // equality above guarantees that the crops and their order are identical.
  const perCard = (provider, index) => medianMs(pairedReads[provider].map(xs=>xs[index]));
  const deltas = pairedReads.dml[0].map((_,i)=>perCard('dml', i) - perCard('cpu-aligned', i));
  const residentCards = {
    count:deltas.length, slowerOnDml:deltas.filter(d=>d>0).length, fasterOnDml:deltas.filter(d=>d<0).length,
  };
  console.log(JSON.stringify({originals:primary.cases.length,rowsPerProcess:summary.timings[0].rows,runs,residentCards}, null, 2));
}

// Vary the first original, without making an artificial capture sequence.
// Each process sees one complete original, including both cards if present.
function firstInputs() {
  const output = [];
  const base = references.get(primary);
  for (const [i, item] of primary.cases.entries()) {
    const manifest = path.join(dir,'first-'+i+'.json');
    if (audit) assert.deepEqual(json(manifest), [item]);
    else put(manifest,[item]);
    const row = {id:item.id};
    for (const runtime of (i % 2 ? ['dml','cpu'] : ['cpu','dml'])) {
      const provider = runtime === 'cpu' ? 'cpu' : 'prepared';
      const dest = path.join(dir,'first-'+i+'-'+runtime);
      const log = execute(runtime,provider,false,dest,false,{manifest,standalone:false});
      assert.match(log,/1 passed; 0 failed/);
      const probe = path.join(dest,'probe');
      const meta = json(path.join(probe,'session.json'));
      assert.equal(meta.mode,provider);
      assert.equal(meta.api,24);
      assert(!meta.profile && meta.dxgi.length === 0 && meta.fallback === null);
      assert.deepEqual(fs.readdirSync(probe), ['session.json']);
      const observed = json(path.join(dest,'results.jsonl'));
      assert.deepEqual(normalize(observed),base[i],item.id+' first-read output');
      checkNative(meta,{provider,runtime},observed.equipment,probe);
      const first = observed.equipment[0];
      assert(first.read_us > 0 && meta.startup_us > 0);
      row[runtime] = {startupUs:meta.startup_us,firstUs:first.read_us,
        detectorUs:first.ocr_trace.model.detection_us,
        recognizerUs:first.ocr_trace.model.recognition_us};
    }
    output.push(row);
  }
  const median = samples => {
    const s = samples.toSorted((a,b)=>a-b);
    return (s[Math.floor((s.length-1)/2)] + s[Math.floor(s.length/2)])/2000;
  };
  console.log(JSON.stringify({firstInputs:output.length,
    cpuMs:median(output.map(r=>r.cpu.firstUs)),
    preparedMs:median(output.map(r=>r.dml.firstUs)),
    deltaMs:median(output.map(r=>r.dml.firstUs-r.cpu.firstUs)),
    faster:output.filter(r=>r.dml.firstUs < r.cpu.firstUs).length}));
  return output;
}
