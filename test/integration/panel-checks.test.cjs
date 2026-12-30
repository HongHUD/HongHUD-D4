'use strict';
const assert = require('node:assert/strict');
const {execFileSync} = require('node:child_process');
const path = require('node:path');
const test = require('node:test');
const {panelFiles} = require('../../scripts/dev/panel-source.cjs');

const root = path.resolve(__dirname, '../..');
const types = path.join(root, 'scripts/dev/panel-types');

test('panel bootstrap requests the locked dev compiler even when npm omits dev packages',
  {skip: process.platform !== 'win32'}, () => {
    // Intercept the install before it can replace the developer's node_modules.
    const command = [
      'function npm { ConvertTo-Json -InputObject $args -Compress; exit 0 }',
      '& ./scripts/dev/Test-HongHUD.ps1 -Scope Panel 6>$null',
    ].join('\n');
    const output = execFileSync('pwsh', ['-NoProfile', '-NonInteractive', '-Command', command], {
      cwd: root, encoding: 'utf8', windowsHide: true,
      env: {...process.env, CI: 'true', NODE_ENV: 'production', npm_config_omit: 'dev'},
    });
    const args = JSON.parse(output);
    assert.equal(args[0], 'ci');
    assert.ok(args.includes('--include=dev'));
    assert.ok(args.includes('--ignore-scripts'));
  });

test('strict panel roots are required files, never optional include patterns', () => {
  const full = require(path.join(types, 'tsconfig.json'));
  const strict = require(path.join(types, 'tsconfig.strict.json'));
  assert.equal(strict.compilerOptions.strict, true);
  assert.deepEqual(strict.include, [], 'disable the inherited full-panel glob');
  assert.deepEqual(strict.files.filter(file => file.endsWith('.d.ts')), full.files);
  const embedded = new Set(panelFiles().map(file => path.resolve(root, file)));
  const scripts = strict.files.filter(file => file.endsWith('.js'));
  assert.ok(scripts.length > 0);
  for (const file of scripts) assert.ok(embedded.delete(path.resolve(types, file)), file);
});
