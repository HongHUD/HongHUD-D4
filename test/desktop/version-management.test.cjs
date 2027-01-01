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
      dataset:{}, showModal(){this.open=true}, close(){this.open=false;this.onclose?.()}, focus(){this.focused=true},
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
  el('version-open').onclick();
  assert.equal(el('version-pin').disabled,false);
  el('version-pin').checked=true;
  el('version-pin').onchange();
  assert.deepEqual(sent.shift(),{update:'pin',fixed:true});
  status({...prefs,fixed:true,stage:'pin',checking:true});
  assert.equal(el('version-check').disabled,true);
  status({...prefs,fixed:true,checking:false});
  el('portable-versions').close();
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
  status({state:'error',code:'backup'});
  status(prefs);
  el('version-data').checked=true;
  el('version-data').onchange();
  el('version-rollback').onclick();
  assert.match(el('version-confirm-impact').textContent,/替换/);
  el('version-confirm').onclick();
  assert.deepEqual(sent.shift(),{update:'rollback',version:'v1.0.0',data:true});
  status({state:'error',code:'previous'});
  status({...prefs,previous:{...prefs.previous,backupBytes:null}});
  assert(el('version-data').disabled && !el('version-data').checked);
  status({...prefs,previous:null});
  assert(el('version-options').hidden);
  status({state:'error',code:'limited',http:429,wait:100});
  assert.match(el('version-notice').textContent,/429.*100 秒/);
});

test('a pin acknowledgement cannot complete an automatic check or enable overlapping switches',()=>{
  const {el,sent,status}=controls();
  status(prefs);
  status({state:'progress',stage:'manifest',checking:true});
  el('version-open').onclick();
  const pin=el('version-pin');
  pin.checked=true;
  pin.onchange();
  pin.onchange();
  status({state:'progress',stage:'manifest',message:'retry',attempt:1,wait:1});
  assert(pin.disabled && pin.checked);
  assert.deepEqual(sent.splice(0),[{update:'pin',fixed:true}]);
  status({...prefs,stage:'pin',checking:true,code:'write'});
  assert(!pin.checked && !pin.disabled);
  assert.match(el('version-notice').textContent,/未能保存/);
  for (const id of ['version-check','version-rollback','update-btn']) {
    assert(el(id).disabled,id);
    el(id).onclick();
  }
  el('version-confirm').onclick();
  assert.deepEqual(sent,[]);
  status({state:'available',message:'v1.0.2'});
  assert(!el('version-rollback').disabled);
  assert.match(el('version-notice').textContent,/未能保存.*v1\.0\.2/);
  pin.checked=true;
  pin.onchange();
  el('version-install').onclick();
  status({...prefs,stage:'pin',checking:false,fixed:true});
  assert.deepEqual(sent,[{update:'pin',fixed:true}]);
  assert(el('version-offer').hidden);
  assert.equal(el('version-notice').dataset.error,'false');
});

test('the confirmation binds both the displayed version and data choice, and closing discards it',()=>{
  const {el,sent,status}=controls();
  const old={...prefs.previous};
  status({...prefs,previous:old});
  status({state:'available',message:'v1.0.2'});
  el('version-install').onclick();
  el('version-rollback').onclick();
  el('version-confirm').onclick();
  assert.deepEqual(sent,[]);
  el('version-open').onclick();
  el('version-rollback').onclick();
  assert.match(el('version-confirm-impact').textContent,/只切换程序/);
  // A delayed DOM mutation must never turn program-only into data restore.
  el('version-data').checked=true;
  old.version='v0.9.9';
  el('version-install').onclick();
  el('version-check').onclick();
  el('version-confirm').onclick();
  el('version-confirm').onclick();
  assert.deepEqual(sent.splice(0),[{update:'rollback',version:'v1.0.0',data:false}]);
  status({state:'error',code:'backup'});
  status(prefs);
  el('version-data').checked=true;
  el('version-data').onchange();
  el('version-rollback').onclick();
  el('portable-versions').close();
  el('version-confirm').onclick();
  el('version-open').onclick();
  assert.equal(el('version-data').checked,false);
  assert(el('version-confirmation').hidden);
  el('version-confirm').onclick();
  el('version-rollback').onclick();
  status({...prefs,previous:{...prefs.previous,version:'v0.9.8',backupBytes:null}});
  el('version-confirm').onclick();
  assert(el('version-confirmation').hidden && el('version-data').disabled);
  assert.deepEqual(sent,[]);
});

test('closing a busy panel cannot release the update or bypass a new confirmation',()=>{
  const {el,sent,status}=controls();
  status(prefs);
  status({state:'available',message:'v1.0.2'});
  el('update-btn').onclick();
  el('version-install').onclick();
  el('portable-versions').close();
  el('version-install').onclick();
  el('version-open').onclick();
  status(prefs);
  status({state:'progress',stage:'manifest',message:'retry',attempt:2,wait:2,switching:true});
  assert.match(el('version-notice').textContent,/GitHub/);
  assert(el('version-pin').disabled && el('version-rollback').disabled);
  el('version-pin').onchange();
  el('version-rollback').onclick();
  el('version-confirm').onclick();
  assert.deepEqual(sent.splice(0),[{update:'install',version:'v1.0.2'}]);
  status({state:'error',code:'timeout'});
  assert(!el('version-install').disabled && !el('version-pin').disabled);
  status({state:'disabled'});
  assert(!el('portable-versions').open);
  status({state:'available',message:'v1.0.3'});
  el('version-open').onclick();
  el('update-btn').onclick();
  el('version-install').onclick();
  assert(!el('portable-versions').open && el('update-btn').hidden);
  assert.deepEqual(sent,[]);
});

test('restart and recovery notices distinguish a stopped switch from completed data recovery',()=>{
  const {el,sent,status}=controls();
  status(prefs);
  for (const [code,expected] of [
    ['interrupted',/意外中断.*已恢复切换前的数据/],
    ['busy',/等当前版本切换完成.*关闭其他助手窗口/],
    ['recovery',/未完成.*保留备份/],
    ['confirmation',/未确认.*重新选择版本/],
    ['importing',/完成或取消.*导入/],
    ['locked',/文件.*占用.*进度/],
    ['unsaved',/未能保存.*已取消版本切换/],
  ]) {
    status({state:'error',stage:'restart',code});
    assert.match(el('update-message').textContent,expected);
    assert(!el('update-message').hidden && !el('version-check').disabled);
    assert.equal(el('version-notice').dataset.error,'true');
  }
  assert.deepEqual(sent,[]);
});

test('portable updater restarts only disposable programs and round-trips a private profile',
  {skip:process.platform!=='win32',timeout:120000},async()=>{
    const run=require('node:util').promisify(execFile);
    const {stdout}=await run('powershell.exe',['-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass',
      '-File',path.join(__dirname,'update-restart.ps1')],{windowsHide:true,timeout:110000});
    assert.match(stdout,/both rollback modes, undo and failed startup passed/);
  });
