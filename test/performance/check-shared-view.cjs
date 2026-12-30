'use strict';
// Offline comparison of the WGC client SRV and the original map-specific
// binding/crop. Never advance a scene from an independent timing iteration.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const [mode, manifest, sources, folder] = process.argv.slice(2);
assert(folder && ['--prepare', '--audit'].includes(mode), 'See test/performance/frame-demand.md');
const read = file => fs.readFileSync(file, 'utf8');
const json = file => JSON.parse(read(file));
const file = name => path.join(folder, name);
const frames = json(manifest);
const {stable, sample} = require('./equipment-originals.cjs')(frames, sources);
const labelled = new Set(frames.filter(f => f.scene === 'WorldMap').map(f => f.id));
const maps = stable.filter(f => labelled.has(f.id));
assert.equal(maps.length, 24);
if (mode === '--prepare') {
  fs.mkdirSync(folder, {recursive:true});
  for (const [name, list] of [['sample', sample], ['maps-only', maps]]) {
    fs.writeFileSync(file(name + '.json'), JSON.stringify(list), {flag:'wx'});
  }
  console.log('Reviewed timing originals:', sample.length, 'Map positives:', maps.length);
  process.exit(0);
}
assert.deepEqual(json(file('sample.json')), sample);
assert.deepEqual(json(file('maps-only.json')), maps);
const median = a => {
  const sorted = a.toSorted((u,v) => u-v);
  assert(sorted.length && sorted.every(Number.isFinite));
  return (sorted[(sorted.length-1)>>1] + sorted[sorted.length>>1])/2;
};
const p95 = a => a.toSorted((u,v) => u-v)[Math.ceil(a.length*.95)-1];
const records = new Map();
const collect = (name, inputs, control, clock, mapOnly = false) => {
  const rows = read(file(name + '.jsonl')).trim().split(/\r?\n/).map(JSON.parse);
  assert.equal(rows.length, inputs.length*48, name);
  let k = 0;
  for (const {id, client:[,,w,h]} of inputs) {
    for (const direct of [true,false]) {
      const key = id + '/' + direct;
      const item = records.get(key) ?? {direct, map:rows[k].world_map, series:{}};
      assert.equal(typeof item.map, 'boolean');
      if (mapOnly) assert.equal(item.map, true, id);
      const series = {};
      for (let i=0; i<24; i++) {
        const r = rows[k++], t = r.timing;
        const arm = [1,2,4,7].includes(i%8);
        assert.deepEqual([r.id,r.index,r.direct,r.arm,r.shared,r.world_map,t.bytes],
          [id,i,direct,arm,arm && !control,item.map,w*h*4], name + ' ' + key);
        assert.equal(!!t.gpu_ns,clock,'Missing or unexpected GPU interval ' + key);
        const metrics = clock ? {mapPass:t.gpu_ns.whispers, gpuTotal:t.gpu_ns.total}
          : {hostTotal:t.total_ns, submit:t.submit_ns, mapWait:t.map_ns, copy:t.copy_ns};
        for (const [stage, ns] of Object.entries(metrics)) {
          assert(Number.isFinite(ns) && ns>0,stage);
          (series[stage] ??= [[],[]])[Number(arm)].push(ns/1000);
        }
      }
      if (mapOnly) continue;
      for (const [stage,pair] of Object.entries(series)) {
        assert(pair.every(a=>a.length===12));
        const group = (item.series[stage] ??= [[],[]])[Number(control)];
        group.push(pair.map(median));
      }
      records.set(key,item);
    }
  }
};
for (const run of [1,2]) {
  collect('warm-'+run,sample,false,false);
  collect('control-'+run,sample,true,false);
  collect('gpu-'+run,sample,false,true);
  collect('gpu-control-'+run,sample,true,true);
}
collect('view-maps',maps,false,false,true);
assert.equal(records.size,sample.length*2);
const stats = [];
for (const direct of [true,false]) {
  const cases = [...records.values()].filter(r => r.direct===direct);
  for (const stage of Object.keys(cases[0].series)) {
    const times = cases.map(v => v.series[stage].flatMap(runs => {
      assert.equal(runs.length, 2);
      return [0,1].map(i=>median(runs.map(run=>run[i])));
    }));
    const a=times.map(r=>r[0]), b=times.map(r=>r[1]);
    const delta=times.map(([x,y])=>y-x), noise=times.map(([,,x,y])=>y-x);
    stats.push({direct,stage,count:times.length,before:median(a),after:median(b),
      p95Before:p95(a),p95After:p95(b),pairedDelta:median(delta),faster:delta.filter(v=>v<0).length,
      controlDelta:median(noise),controlAbsP95:p95(noise.map(Math.abs))});
  }
}
console.log(JSON.stringify({unit:'us',timed:sample.length,positiveMaps:maps.length,stats},null,2));
