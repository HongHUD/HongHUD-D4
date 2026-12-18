const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

function layout(root) {
  const script = path.resolve(__dirname, '../../scripts/build/Get-SourceLayout.ps1');
  const result = execFileSync('powershell.exe', [
    '-NoProfile', '-ExecutionPolicy', 'RemoteSigned', '-Command',
    '$ErrorActionPreference = "Stop"; & $env:LAYOUT_SCRIPT -Root $env:LAYOUT_ROOT | ConvertTo-Json -Compress'
  ], {
    env: {...process.env, LAYOUT_SCRIPT: script, LAYOUT_ROOT: root},
    windowsHide: true, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe']
  });
  return JSON.parse(result);
}

test('launcher resolves both binaries and catalog from one worktree', {skip: process.platform !== 'win32'}, t => {
  assert.deepEqual(layout(path.resolve(__dirname, '../..')), {
    Desktop: 'src/desktop', Overlay: 'src/overlay', Catalog: 'src/shared/catalog.json'
  });
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'HongHUD old layout '));
  t.after(() => fs.rmSync(root, {recursive: true, force: true}));
  function add(file) {
    const target = path.join(root, file);
    fs.mkdirSync(path.dirname(target), {recursive: true});
    fs.writeFileSync(target, '');
  }
  add('desktop_native/Cargo.toml');
  add('overlay_native/Cargo.toml');
  add('desktop_native/src/catalog.json');
  assert.deepEqual(layout(root), {
    Desktop: 'desktop_native', Overlay: 'overlay_native', Catalog: 'desktop_native/src/catalog.json'
  });
  add('shared/catalog.json');
  assert.equal(layout(root).Catalog, 'shared/catalog.json');
  add('src/desktop/Cargo.toml');
  assert.throws(() => layout(root), /src\/overlay\/Cargo.toml/);
});
