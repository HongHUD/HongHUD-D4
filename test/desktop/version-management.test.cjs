const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const {execFile} = require('node:child_process');
const {mountPanel} = require('./panel-harness.cjs');

function controls() {
  const data = new Map();
  const sent = [];
  const el = id => {
    if (!data.has(id)) data.set(id, {
      dataset:{}, showModal(){this.open=true}, focus(){this.focused=true},
    });
    return data.get(id);
  };
  const panel={
    document:{getElementById:el,querySelectorAll:()=>[],createElement:()=>({})},
    window:{matchMedia:()=>({addEventListener(){}}),ipc:{postMessage:m=>sent.push(JSON.parse(m))}},
  };
  mountPanel(panel);
  assert.deepEqual(sent.shift(),{ready:true});
  return {el,sent,status:panel.updateStatus};
}

const prefs={state:'preferences',version:'v1.0.1',fixed:false,
  previous:{version:'v1.0.0',backupBytes:4000,undo:false}};

test('only a user-confirmed version can install and a pin suppresses that action',()=>{
  const {el,sent,status}=controls();
  status(prefs);
  status({state:'progress',stage:'manifest',checking:true});
  assert.equal(el('version-pin').disabled,false);
  el('version-pin').checked=true;
  el('version-pin').onchange();
  assert.deepEqual(sent.shift(),{update:'pin',fixed:true});
  status({...prefs,fixed:true});
  el('update-btn').onclick();
  assert.equal(el('portable-versions').open,true);
  el('version-check').onclick();
  assert.deepEqual(sent.shift(),{update:'check'});
  status({state:'available',message:'v1.0.2'});
  assert.equal(el('version-offer').hidden,true);
  el('version-install').onclick();
  assert.equal(sent.length,0);
  status(prefs);
  assert.equal(el('version-offer').hidden,false);
  el('version-install').onclick();
  el('version-install').onclick();
  assert.deepEqual(sent.splice(0),[{update:'install',version:'v1.0.2'}]);
  status({state:'progress',stage:'manifest',message:'retry',wait:1,attempt:1});
  assert.equal(el('version-pin').disabled,true);
  status({state:'error',stage:'download',code:'timeout'});
  assert.match(el('version-install').textContent,/重试/);
  el('version-install').onclick();
  assert.deepEqual(sent,[{update:'install',version:'v1.0.2'}]);
  status({state:'error',code:'version'});
  assert.equal(el('version-offer').hidden,true);
  status({state:'disabled'});
  assert(el('version-open').hidden && el('update-btn').hidden);
});

test('rollback needs its own confirmation, keeps current data by default and checks backup availability',()=>{
  const {el,sent,status}=controls();
  status(prefs);
  el('version-open').onclick();
  el('version-rollback').onclick();
  assert.equal(sent.length,0);
  assert.equal(el('version-confirmation').hidden,false);
  assert.equal(el('version-cancel').focused,true);
  el('version-cancel').onclick();
  el('version-confirm').onclick();
  assert.equal(sent.length,0);
  el('version-rollback').onclick();
  el('version-confirm').onclick();
  assert.deepEqual(sent.shift(),{update:'rollback',version:'v1.0.0',data:false});
  status(prefs);
  el('version-data').checked=true;
  el('version-data').onchange();
  el('version-rollback').onclick();
  assert.match(el('version-confirm-impact').textContent,/替换/);
  el('version-confirm').onclick();
  assert.deepEqual(sent.shift(),{update:'rollback',version:'v1.0.0',data:true});
  status({...prefs,previous:{...prefs.previous,backupBytes:null}});
  assert(el('version-data').disabled && !el('version-data').checked);
  status({...prefs,previous:null});
  assert(el('version-options').hidden);
  status({state:'error',code:'limited',http:429,wait:100});
  assert.match(el('version-notice').textContent,/429.*100 秒/);
});

test('portable updater restarts only disposable programs and round-trips a private profile',
  {skip:process.platform!=='win32',timeout:120000},async()=>{
    const run=require('node:util').promisify(execFile);
    const {stdout}=await run('powershell.exe',['-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass',
      '-File',path.join(__dirname,'update-restart.ps1')],{windowsHide:true,timeout:110000});
    assert.match(stdout,/both rollback modes, undo and failed startup passed/);
  });
