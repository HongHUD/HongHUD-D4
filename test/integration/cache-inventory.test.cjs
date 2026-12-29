'use strict';
const assert = require('node:assert/strict');
const {execFileSync} = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');

test('cache preview selects only old incremental outputs below a Cargo tag', {skip: process.platform !== 'win32'}, t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'HongHUD cache '));
  t.after(() => fs.rmSync(root, {recursive:true, force:true}));
  const file = 'scripts/maintenance/Clear-IncrementalCache.ps1';
  const tool = path.join(root, file);
  fs.mkdirSync(path.dirname(tool), {recursive:true});
  fs.copyFileSync(path.resolve(__dirname, '../..', file), tool);
  function put(name, data) {
    const dest = path.join(root, name);
    fs.mkdirSync(path.dirname(dest), {recursive:true});
    fs.writeFileSync(dest, data);
  }
  const signature = 'Signature: 8a477f597d28d172789f06886806bc55';
  put('src/desktop/target/CACHEDIR.TAG', signature);
  put('src/overlay/target/CACHEDIR.TAG', 'not a Cargo target');
  put('.local/CACHEDIR.TAG', signature);
  const entry = 'debug/incremental/sample-0123456789abc/s-aaa-bbb-ccc/';
  for (const dir of ['src/desktop/target', 'src/overlay/target', '.local', 'dist/dev-target']) {
    put(dir + '/' + entry + 'dep-graph.bin', 'bytes');
  }
  const preview = () => execFileSync('pwsh', ['-NoProfile','-NonInteractive','-Command',
    'ConvertTo-Json -InputObject @(& $env:CACHE_TEST_SCRIPT) -Compress'],
    {env:{...process.env,CACHE_TEST_SCRIPT:tool},encoding:'utf8',windowsHide:true});
  assert.deepEqual(JSON.parse(preview()), []);
  const old = new Date(Date.now() - 10 * 86400_000);
  function ageAll() {
    for (const file of fs.readdirSync(root, {recursive:true})) fs.utimesSync(path.join(root, file), old, old);
  }
  ageAll();
  assert.deepEqual(JSON.parse(preview()), [{Action:'Preview',Bytes:5,
    Path:path.normalize('src/desktop/target/debug/incremental/sample-0123456789abc')}]);
  put('src/desktop/target/' + entry + 'unknown.txt', 'keep');
  ageAll();
  assert.deepEqual(JSON.parse(preview()), []);
  assert.equal(fs.readFileSync(path.join(root,'src/desktop/target',entry,'dep-graph.bin'),'utf8'), 'bytes');
});
