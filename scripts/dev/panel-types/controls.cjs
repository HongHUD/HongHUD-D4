'use strict';
const fs = require('node:fs');
const path = require('node:path');
const {panelFiles} = require('../panel-source.cjs');
const {checkDependencies} = require('./dependencies.cjs');
const ts = require('typescript');
const root = path.resolve(__dirname, '../../..');

// Read the actual markup. A renamed id or exchanging an input for a label
// must be caught even when the affected control is only used behind a menu.
const html = fs.readFileSync(path.join(root, 'src/desktop/web/panel.html'), 'utf8');
const controls = new Map();
for (const [, tag, id] of html.matchAll(/<([a-z0-9]+)\b[^>]*?\sid="([^"]+)"/g)) {
  if (controls.has(id)) throw Error('Duplicate panel id ' + id);
  controls.set(id, tag);
}
const out = path.join(__dirname, 'node_modules/.cache/honghud');
fs.mkdirSync(out, {recursive:true});
const members = Array.from(controls, ([id,tag]) =>
  '  ' + JSON.stringify(id) + ': HTMLElementTagNameMap[' + JSON.stringify(tag) + ']');
fs.writeFileSync(path.join(out, 'controls.d.ts'), 'interface PanelControls {\n' + members.join('\n') + '\n}\n');

// Guard both passes against missing files, spelling mistakes and empty checks.
const scripts = new Set(panelFiles().map(name => path.resolve(root, name)));
for (const config of ['tsconfig.json','tsconfig.strict.json']) {
  const parsed = ts.getParsedCommandLineOfConfigFile(path.resolve(__dirname, config), {}, {
    ...ts.sys, onUnRecoverableConfigFileDiagnostic: error => { throw Error(error.messageText); }
  });
  const files = parsed.fileNames.filter(name => name.endsWith('.js')).map(name => path.resolve(name));
  const unknown = files.find(name => !scripts.has(name));
  if (unknown) throw Error(config + ': script not in panel-scripts.txt: ' + path.relative(root, unknown));
  if (!files.length || (config === 'tsconfig.json' && files.length !== scripts.size)) {
    throw Error(config + ' does not match the embedded scripts');
  }
  if (config === 'tsconfig.json') checkDependencies([...scripts], parsed);
  console.log(config + ' · ' + files.length + ' scripts · ' + controls.size + ' controls');
}
