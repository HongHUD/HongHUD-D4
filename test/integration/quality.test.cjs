'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const root = path.resolve(__dirname, '../../src/telemetry');
const valid = {schema:1, version:'v1.2.3', channel:'portable', counts:{sessions:1,fresh:20,d2core_ok:3}};
const options = {ALLOWED_RELEASES:'v1.2.3,v1.2.4', RATE_LIMIT:{async limit({key}) {
  assert.equal(key, 'quality');
  return {success:true};
}}};
const endpoint = 'https://example.invalid/v1/quality';
async function post(payload, env, init={}) {
  const {default: worker} = await import('../../src/telemetry/worker.mjs');
  const req = new Request(endpoint, {
    method:'POST', headers:{'Content-Type':'application/json'},
    body: typeof payload === 'string' ? payload : JSON.stringify(payload), ...init,
  });
  return (await worker.fetch(req,env)).status;
}

test('quality endpoint rejects unexpected data, unsupported versions and oversized requests before storage',async()=>{
  let touched = false;
  const env = {...options,DB:{prepare(){ touched=true; throw new Error('unexpected database access'); }}};
  for (const patch of [{schema:2},{channel:'debug'},{version:'v1.2.5'},{version:'v1.2.3-dev'},
    {name:'private'},{counts:{}},{counts:[]},{counts:{screenshot:1}},{counts:{fresh:-1}},
    {counts:{fresh:1.5}},{counts:{ocr_fast:100001}},{counts:{sessions:2}},{counts:{d2core_ok:'1'}}]) {
    assert.equal(await post({...valid,...patch},env),400);
  }
  assert.equal(await post(' '.repeat(2048)+JSON.stringify(valid),env),400);
  assert.equal(await post('{',env),400);
  assert.equal(await post(valid,env,{headers:{'Content-Type':'application/json',Cookie:'a=b'}}),415);
  assert.equal(await post(valid,{...env,RATE_LIMIT:null}),503);
  assert.equal(await post(valid,{...env,RATE_LIMIT:{limit:async()=>({success:false})}}),429);
  assert.equal(await post(valid,{...env,ALLOWED_RELEASES:''}),503);
  for (const bad of ['v01.2.3','v1.2.65536','v1.2.3-rc.1',42]) {
    assert.equal(await post({...valid,version:bad},{...env,ALLOWED_RELEASES:bad}),503);
  }
  assert.equal(touched,false);
  const {default: worker} = await import('../../src/telemetry/worker.mjs');
  assert.equal((await worker.fetch(new Request(endpoint),env)).status,405);
  assert.equal((await worker.fetch(new Request(endpoint+'?data=x'),env)).status,404);
  assert.equal((await worker.fetch(new Request('https://example.invalid/report'),env)).status,404);
});

test('D1 SQL adds counters by UTC day, version and channel without storing individual reports',async t=>{
  let DatabaseSync;
  try { ({DatabaseSync} = require('node:sqlite')); }
  catch { return t.skip('Requires a Node release with node:sqlite'); }
  const db = new DatabaseSync(':memory:');
  t.after(()=>db.close());
  const schema = fs.readFileSync(path.join(root,'schema.sql'),'utf8');
  db.exec(schema);
  db.exec(schema);
  const env = {...options,DB:{
    prepare(sql) { return {bind(...args){ return {async run(){
      const result = db.prepare(sql).run(...args);
      return {success:result.changes===1};
    }}; }}; },
  }};
  for(let i=0;i<3;i++) assert.equal(await post(valid,env),204);
  assert.equal(await post({...valid,channel:'store'},env),204);
  const row=db.prepare("SELECT * FROM report WHERE channel='portable'").get();
  assert.equal(row.sessions,3);
  assert.equal(row.batches,3);
  assert.equal(row.fresh,60);
  assert.equal(row.import_ok,9);
  assert.equal(row.ocr_completed,0);
  const {summarize} = require('../../scripts/maintenance/quality-report.cjs');
  const reports = summarize([{results:db.prepare('SELECT * FROM report').all()}]);
  assert.equal(reports.length,2);
  const summary = reports.find(r=>r.版本.endsWith('portable'));
  assert.equal(summary.会话,3);
  assert.equal(summary.d2core,'0.00%');
  assert.equal(summary.OCR失败率,'—');
  assert.equal(summary.捕获失败率,'0.00%');
  assert.equal(db.prepare('SELECT count(*) AS n FROM daily').get().n,2);
  db.exec("UPDATE daily SET day=date('now','-30 days')");
  assert.equal(db.prepare('SELECT count(*) AS n FROM report').get().n,0);
  assert.equal(await post({...valid,version:'v1.2.4'},env),204);
  assert.equal(db.prepare('SELECT count(*) AS n FROM daily').get().n,1);
  assert.deepEqual(db.prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").all()
    .map(row=>row.name),['daily','operations_daily']);
  assert.equal(db.prepare("SELECT count(*) AS n FROM operations_daily").get().n,0);
  assert.doesNotMatch(Object.keys(row).join(' '), /email|name|epoch|address|raw|device|identifier/i);
});
