// Generate a standalone HTML file. Real reports only enter the browser's memory.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const root = path.resolve(__dirname, '../../..');
const asset = (name) => fs.readFileSync(path.join(__dirname, name), 'utf8').replaceAll('\r\n', '\n');
const hash = (js) => crypto.createHash('sha256').update(js).digest('base64');

function build(demo = false) {
  const limits = require('../../../src/shared/diagnostics/metrics.json');
  const icon = fs.readFileSync(path.join(root, 'brand/honghud-icon-64.png')).toString('base64');
  const seed = demo ? require('./demo.cjs').exampleRows.toString() : 'null';
  const script = [
    "'use strict';",
    asset('model.cjs'),
    asset('dashboard.js'),
    'mountDashboard(createOperationsModel(' + JSON.stringify(limits) + '),' + seed + ');',
  ]
    .join('\n')
    .replaceAll('\r\n', '\n');
  new (require('node:vm').Script)(script);
  if (/<\/script/i.test(script)) throw Error('脚本中包含不允许的结束标签');
  return asset('shell.html')
    .replaceAll('@@icon@@', 'data:image/png;base64,' + icon)
    .replace('@@hash@@', hash(script))
    .replace('@@css@@', () => asset('dashboard.css'))
    .replace('@@js@@', () => script);
}

if (require.main === module) {
  const args = process.argv.slice(2);
  if (args.length > 1 || (args.length && args[0] !== '--demo')) {
    throw Error('用法：node scripts/maintenance/operations/build.cjs [--demo]');
  }
  const demo = args.includes('--demo');
  const output = path.join(root, '.local', demo ? 'operations-demo.html' : 'operations.html');
  fs.mkdirSync(path.dirname(output), { recursive: true });
  fs.writeFileSync(output, build(demo));
  console.log(output);
}
module.exports = { build };
