'use strict';
const { readFileSync } = require('node:fs');
const { resolve } = require('node:path');

const root = resolve(__dirname, '../..');
const manifest = 'src/desktop/panel-scripts.txt';

function panelFiles() {
  const names = readFileSync(resolve(root, manifest), 'utf8').replace(/\r?\n$/, '').split(/\r?\n/);
  if (names.at(-1) !== 'panel.js' || names.length !== new Set(names).size ||
      names.some(name => !/^(?:panel\/)?[a-z_-]+\.js$/.test(name))) {
    throw new Error('Invalid or repeated panel script in ' + manifest);
  }
  return names.map(name => 'src/desktop/web/' + name);
}

function panelSource() {
  return panelFiles().map(name => readFileSync(resolve(root, name), 'utf8')).join('\n');
}

// Match overlay_states::script() rather than substituting a test-only state table.
function panelScript(host = '') {
  const source = readFileSync(resolve(root, 'src/shared/overlay_states.rs'), 'utf8');
  const states = {};
  for (const [, key, wire, tone, label] of source.matchAll(/(\w+)\s*=>\s*"([^"]+)",\s*"([^"]+)",\s*"([^"]+)";/g))
    states[key] = [wire, tone, label];
  if (!states.WaitingGame) throw Error('Missing overlay state table');
  return panelSource().replace('/* OVERLAY_STATES */', () =>
    'const overlayStates = ' + JSON.stringify(states) + ';\n' + host);
}

module.exports = { manifest, panelFiles, panelSource, panelScript };
