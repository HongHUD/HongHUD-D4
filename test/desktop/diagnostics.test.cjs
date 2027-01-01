const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const {mountPanel} = require('./panel-harness.cjs');

const source = file => fs.readFileSync(path.join(__dirname, '../../src/desktop/web', file), 'utf8');

test('diagnostics settings expose the four limits and send independent changes to Rust', () => {
  const html = source('panel.html');
  const select = html.match(/<select id="diagnostics-max-mb" disabled>([\s\S]+?)<\/select>/)[1];
  assert.deepEqual([...select.matchAll(/<option value="(\d+)"[^>]*>(\d+) MB<\/option>/g)]
    .map(([, value, label]) => [value, label]), [['1', '1'], ['2', '2'], ['5', '5'], ['10', '10']]);
  assert.match(select, /<option value="5" selected>/);
  assert.match(html, /id="diagnostics-enabled"[^>]+checked disabled/);
  assert.match(html, /记录诊断日志（含运行日志与性能）/);

  const elements = new Map();
  const messages = [];
  const element = id => {
    if (!elements.has(id)) elements.set(id, { disabled: true });
    return elements.get(id);
  };
  const context = {
    document: { getElementById: element, querySelectorAll: () => [], createElement: () => ({}) },
    window: { ipc: { postMessage: message => messages.push(JSON.parse(message)) },
      matchMedia: () => ({ addEventListener() {} }) },
  };
  mountPanel(context);
  assert.deepEqual(messages.shift(), { ready: true });
  const check = element('diagnostics-enabled');
  const limit = element('diagnostics-max-mb');
  const logPath = 'C:\\HongHUD\\diagnostics.jsonl';
  const reply = (enabled, maxMb, error) => context.diagnosticsSettings({ enabled, maxMb, path: logPath, error });
  reply(false, 2);
  assert.equal(element('snapshot-hotkey').value,'7');
  assert.equal(element('boss-gameplay-only').checked,false);
  element('snapshot-hotkey').value = '11';
  element('snapshot-hotkey').onchange();
  assert.deepEqual(messages.shift(), {snapshot_hotkey:11});
  context.diagnosticsSettings({enabled:false,maxMb:2,path:logPath,snapshotKey:11});
  element('boss-gameplay-only').checked = true;
  element('boss-gameplay-only').onchange();
  assert.deepEqual(messages.shift(), {boss_gameplay_only:true});
  element('open-scene-reports').onclick();
  assert.deepEqual(messages.shift(), {open_scene_reports:true});
  element('open-log-directory').onclick();
  assert.deepEqual(messages.shift(), {open_log_directory:true});
  reply(false, 2);
  assert.equal(check.checked, false);
  assert.equal(limit.value, '2');
  assert.equal(element('diagnostics-log-path').textContent, logPath);
  const mini = element('hellwyrm-minimap'), world = element('hellwyrm-world');
  assert.match(html, /id="hellwyrm-minimap"/);
  assert.match(html, /id="hellwyrm-world"/);
  assert.equal(element('hellwyrm-options').disabled, true);
  assert.equal(element('hellwyrm-unavailable').hidden, false);
  context.diagnosticsSettings({enabled:false, maxMb:2, path:logPath, hellwyrmAvailable:true});
  assert.equal(element('hellwyrm-options').disabled, false);
  assert.equal(element('hellwyrm-unavailable').hidden, true);
  assert.equal(mini.checked && world.checked, true);
  mini.checked = false;
  mini.onchange();
  assert.deepEqual(messages.shift(), {hellwyrm_minimap:false});
  assert.equal(mini.disabled && world.disabled && check.disabled, true);
  context.diagnosticsSettings({enabled:false, maxMb:2, path:logPath, hellwyrmAvailable:true, hellwyrmMinimap:false, hellwyrmWorld:true});
  assert.equal(mini.checked || world.disabled, false);
  assert.equal(world.checked, true);
  world.checked = false;
  world.onchange();
  assert.deepEqual(messages.shift(), {hellwyrm_world:false});
  context.diagnosticsSettings({enabled:false, maxMb:2, path:logPath, hellwyrmAvailable:true, hellwyrmMinimap:false, hellwyrmWorld:true, error:'保存失败'});
  assert.equal(world.checked, true);
  assert.equal(element('settings-feedback').textContent, '保存失败');
  reply(false, 2);

  const details = element('always-show-details');
  assert.equal(details.checked, true);
  assert.match(element('context-hint').textContent, /自动展开/);
  context.diagnosticsSettings({enabled:false, maxMb:2, path:logPath, alwaysShowDetails:false});
  assert.equal(details.checked, false);
  details.checked = true;
  details.onchange();
  assert.deepEqual(messages.shift(), { always_show_affix_details: true });
  assert.equal(details.disabled, true);
  context.diagnosticsSettings({enabled:false, maxMb:2, path:logPath, alwaysShowDetails:true});
  assert.equal(details.disabled, false);
  assert.match(element('context-hint').textContent, /自动展开/);
  details.checked = false;
  details.onchange();
  assert.deepEqual(messages.shift(), { always_show_affix_details: false });
  context.diagnosticsSettings({enabled:false, maxMb:2, path:logPath, alwaysShowDetails:false});
  assert.match(element('context-hint').textContent, /F8/);

  limit.value = '5';
  limit.onchange();
  assert.deepEqual(messages.shift(), { diagnostics_max_mb: 5 });
  assert.equal(check.disabled && limit.disabled, true);
  reply(false, 5);
  assert.equal(limit.value, '5');
  assert.equal(check.disabled || limit.disabled, false);

  check.checked = true;
  check.onchange();
  assert.deepEqual(messages.shift(), { perf_telemetry: true });
  reply(false, 5, '无法保存诊断日志设置');
  assert.equal(check.checked, false);
  assert.equal(element('settings-feedback').hidden, false);
  assert.equal(element('settings-feedback').textContent, '无法保存诊断日志设置');
  reply(true, 5);
  assert.equal(check.checked, true);
  assert.equal(element('settings-feedback').hidden, true);
});

function qualityPanel() {
  const controls = new Map(), sent = [];
  const byId = id => {
    if (!controls.has(id)) controls.set(id, {
      open:false, showModal(){this.open=true;}, focus(){this.focused=true;}, scrollIntoView(){},
    });
    return controls.get(id);
  };
  const app = mountPanel({
    document: {getElementById:byId,querySelectorAll:()=>[],createElement:()=>({})},
    window: {ipc:{postMessage:raw=>sent.push(JSON.parse(raw))},matchMedia:()=>({addEventListener(){}})},
  });
  assert.deepEqual(sent.shift(),{ready:true});
  const settings = {enabled:false, maxMb:5, path:'diagnostics.jsonl',
    qualityNotice:{recipient:'receiver',host:'example.invalid',region:'region'},
    qualityChoice:true, qualityStarted:true};
  return {byId, sent, apply:patch=>app.diagnosticsSettings({...settings,...patch})};
}

test('default quality reporting is announced without a modal or an affirmative IPC message', () => {
  const {byId, sent, apply} = qualityPanel();
  const html = source('panel.html');
  assert.match(html,/id="quality-enabled"[^>]+disabled/);
  assert.doesNotMatch(html,/quality-dialog|同意并开启/);
  for(const notice of ['活跃与回访间隔','窗口尺寸和输入方式','显存区间','60 个完整 UTC 日和当天','设备标识']){
    assert.ok(html.includes(notice),notice);
  }
  const banner = byId('quality-banner'), check = byId('quality-enabled');
  apply();
  assert.equal(byId('settings').open,false);
  assert.equal(banner.hidden,false);
  assert.equal(check.checked,true);
  assert.equal(byId('diagnostics-enabled').checked,false);
  assert.match(byId('quality-destination').textContent,/receiver.*example.invalid.*region/);
  byId('quality-review').onclick();
  assert.equal(byId('settings').open,true);
  assert.equal(check.focused,true);
  assert.equal(byId('quality-details').open,true);
  byId('quality-privacy').onclick();
  assert.deepEqual(sent.shift(),{open_privacy:true});
  apply({error:'Privacy notice unavailable'});
  assert.equal(byId('settings-feedback').textContent,'Privacy notice unavailable');
  byId('settings').open=false;
  byId('quality-dismiss').onclick();
  apply({enabled:true});
  assert.equal(banner.hidden,true);
  assert.equal(check.checked,true);
  assert.deepEqual(sent,[]);
});

test('switching off from the banner or settings leaves local logging independent', () => {
  const {byId, sent, apply} = qualityPanel();
  const check = byId('quality-enabled'), stop = byId('quality-stop');
  apply();
  stop.onclick();
  stop.onclick();
  assert.deepEqual(sent,[{quality_sharing:false}]);
  assert.equal(check.disabled,true);
  apply({qualityChoice:false, qualityStarted:false, error:'Failed to save'});
  assert.equal(byId('settings').open,true);
  assert.equal(byId('settings-feedback').textContent,'Failed to save');
  assert.equal(check.checked,false);
  assert.equal(check.disabled,false);
  assert.equal(byId('quality-banner').hidden,true);
  assert.equal(byId('diagnostics-enabled').checked,false);
  check.checked=true;
  check.onchange();
  apply({qualityStarted:false});
  assert.equal(check.checked,true);
  assert.equal(byId('quality-banner').hidden,true);
  check.checked=false;
  check.onchange();
  apply({qualityChoice:false,qualityStarted:false,enabled:true});
  assert.equal(check.checked,false);
  assert.equal(byId('diagnostics-enabled').checked,true);
  assert.deepEqual(sent,[{quality_sharing:false},{quality_sharing:true},{quality_sharing:false}]);
});

test('a failed stop can be retried without ever switching reporting back on', () => {
  const {byId,sent,apply} = qualityPanel();
  const retry = byId('quality-retry');
  apply();
  assert.equal(retry.hidden,true);
  byId('quality-stop').onclick();
  apply({qualityChoice:false,qualityStopUnsaved:true,error:'Cannot save'});
  assert.equal(retry.hidden,false);
  assert.equal(byId('quality-enabled').checked,false);
  retry.onclick();
  retry.onclick();
  assert.equal(retry.disabled,true);
  apply({qualityChoice:false,qualityStopUnsaved:false});
  assert.equal(retry.hidden,true);
  assert.equal(byId('quality-enabled').checked,false);
  assert.deepEqual(sent,[{quality_sharing:false},{quality_sharing:false}]);
});

test('no receiver, changed notice and persisted opt-outs never enable reporting from the UI', () => {
  const {byId, sent, apply} = qualityPanel();
  const check = byId('quality-enabled');
  for (const choice of [null,false]) {
    apply({qualityChoice:choice});
    assert.equal(check.checked,false);
    assert.equal(byId('quality-banner').hidden,true);
    assert.equal(byId('settings').open,false);
  }
  apply({qualityNotice:null});
  assert.equal(check.disabled,true);
  assert.equal(check.checked,false);
  assert.equal(byId('quality-details').hidden,true);
  assert.equal(byId('quality-option').hidden,true);
  assert.match(byId('quality-state').textContent,/未接入统计服务/);
  check.onchange();
  assert.deepEqual(sent,[]);
});
