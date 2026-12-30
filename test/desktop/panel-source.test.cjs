'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const vm = require('node:vm');
const {panelFiles, panelSource, panelScript} = require('../../scripts/dev/panel-source.cjs');

test('panel dependencies must precede their consumers, including deferred callbacks', t => {
  const types = path.resolve(__dirname, '../../scripts/dev/panel-types');
  const compiler = path.join(types, 'node_modules/typescript');
  if (!fs.existsSync(compiler)) return t.skip('Run the panel check to install the locked compiler');
  const ts = require(compiler);
  const {checkDependencies} = require(path.join(types, 'dependencies.cjs'));
  const config = ts.getParsedCommandLineOfConfigFile(path.join(types, 'tsconfig.json'), {}, ts.sys);
  const files = panelFiles().map(file => path.resolve(__dirname, '../..', file));
  checkDependencies(files, config);
  // Move the library ahead of the import dialog it calls from event handlers.
  const library = files.findIndex(file => path.basename(file) === 'shelf.js');
  const dialog = files.findIndex(file => path.basename(file) === 'import_dialog.js');
  assert.ok(dialog >= 0 && dialog < library);
  files.splice(dialog, 0, ...files.splice(library, 1));
  assert.throws(() => checkDependencies(files, config), /shelf\.js:.*importFlow.*import_dialog\.js/);
});

test('the ordered panel manifest embeds every component once and excludes importer scripts', () => {
  const base = 'src/desktop/web/';
  const modules = fs.readdirSync(path.join(__dirname,'../..',base,'panel'))
    .filter(name => name.endsWith('.js')).map(name => base + 'panel/' + name);
  const paths = panelFiles();
  assert.deepEqual([...paths].sort(), [...modules,base+'panel.js',base+'target_card.js'].sort());
  assert.equal(paths.at(-1), base + 'panel.js');
  assert.equal(panelSource().split('/* OVERLAY_STATES */').length, 2);
  assert.doesNotMatch(panelScript(), /<\/script|\/\* OVERLAY_STATES \*\//i);
});

test('all host callbacks exist when the panel announces readiness', () => {
  const messages = [];
  const callbacks = [
    'loadCatalogs', 'loadLanguagePack', 'setShelf', 'historyList', 'removedGuide', 'updateBadge',
    'articleLinks', 'dismissOffer', 'feedback', 'importDone', 'offerError', 'pasteGuide', 'previewGuide',
    'show', 'selected', 'connecting', 'heroNotice', 'runtime', 'stopped', 'coreUpdated', 'cacheTargetCards',
    'diagnosticsSettings', 'updateStatus', 'bossSettings', 'bossTick',
  ];
  const scope = {
    document: {getElementById: () => ({}), querySelectorAll: () => [], createElement: () => ({})},
    window: {
      matchMedia: () => ({addEventListener() {}}),
      ipc: {postMessage(text) {
        messages.push(JSON.parse(text));
        for (const key of callbacks) assert.equal(typeof scope[key], 'function', key);
      }},
    },
  };
  vm.runInNewContext(panelScript(),scope);
  assert.deepEqual(messages,[{ready:true}]);
  for (const local of ['drawShelf', 'selectOffer', 'itemEnhancement', 'gearMode']) {
    assert.equal(scope[local],undefined,local);
  }
});

test('status projection keeps the native pause reason distinct from F9 and a missing plan', () => {
  const scope = {
    document: {getElementById: () => ({}), querySelectorAll: () => [], createElement: () => ({})},
    window: {matchMedia: () => ({addEventListener() {}}), ipc: {postMessage() {}}},
  };
  const describe = vm.runInNewContext(panelScript() + '\ndescribeOverlay',scope);
  const idle = {variant:0, state:'idle', visible:false};
  assert.match(describe(idle,'',{}).label, /F9/);
  const unavailable = {...idle, visibility_requested:true};
  assert.match(describe(unavailable,'',{}).label, /切换方案/);
  const paused = describe({...unavailable,state:'resolution_too_low'},'',{});
  assert.equal(paused.visibility, '识别已暂停');
  assert.match(paused.hint,/1080/);
  const active = describe({...idle, state:'affixes', visible:true, last_match:'affixes'},'',{});
  assert.equal(active.previous,active.label);
  assert.equal(active.hint,'');
});

test('preview host retains every panel preference across independent acknowledgements', () => {
  const elements = new Map();
  function element(id) {
    if (!elements.has(id)) elements.set(id, {});
    return elements.get(id);
  }
  const scope = vm.createContext({
    // No live server, stored guides, timers or game are needed for the IPC round trip.
    fetch: () => new Promise(() => {}),
    document: {getElementById: element, querySelectorAll: () => [], createElement: () => ({})},
    window: {matchMedia: () => ({addEventListener() {}})},
  });
  vm.runInContext(fs.readFileSync(path.join(__dirname,'../../scripts/dev/panel-preview-host.js'),'utf8'),scope);
  vm.runInContext(panelScript(),scope);
  const changes = [
    ['snapshot-hotkey','value','11'],
    ['boss-gameplay-only','checked',true],
    ['diagnostics-enabled','checked',true],
    ['diagnostics-max-mb','value','5'],
    ['always-show-details','checked',false],
    ['hellwyrm-minimap','checked',false],
    ['hellwyrm-world','checked',false],
  ];
  for (const [id, field, value] of changes) {
    element(id)[field] = value;
    element(id).onchange();
    assert.equal(element(id).disabled,false,id);
    assert.equal(element(id)[field],value,id);
  }
  for (const [id, field, value] of changes) assert.equal(element(id)[field],value,id);
});
