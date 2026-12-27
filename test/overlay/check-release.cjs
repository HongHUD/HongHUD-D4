'use strict';
// Only run individually reviewed cases. Listing tests never loads a game frame.
const assert = require('node:assert/strict');
const {execFileSync} = require('node:child_process');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

const ocr = 'equipment_replay::both_25cq_screens_highlight_matching_affixes';
const pending = ['constructed', 'edited', 'unverified', 'mixed'];
const groups = ['logic', 'originals', ...pending];

function list(text) {
  return text.trim().split(/\r?\n/).map(line => {
    const match = /^([\w:]+): test$/.exec(line);
    assert.ok(match, 'Unexpected test listing: ' + line);
    return match[1];
  });
}

function review(cases, all, ignored) {
  assert.deepEqual(Object.keys(cases).sort(), [...groups].sort(), 'Unexpected review categories');
  const available = new Set(all);
  for (const name of ignored) assert.ok(available.delete(name), 'Invalid ignored test: ' + name);
  assert.ok(ignored.includes(ocr), 'Missing packaged OCR check');
  for (const group of groups) {
    assert.ok(Array.isArray(cases[group]), 'Missing list: ' + group);
    for (const name of cases[group]) {
      assert.ok(available.delete(name), 'Unknown, ignored or duplicate test: ' + name);
    }
  }
  assert.equal(available.size, 0, 'Review new tests before running them: ' + [...available].join(', '));
  assert.ok(cases.logic.length && cases.originals.length, 'Missing required checks');
}

function verifyOriginals(records) {
  const files = new Set();
  for (const {file, source, client, sha256} of records) {
    assert.ok(source && !files.has(file), 'Missing source or duplicate file: ' + file);
    assert.ok(client.length === 2 && client.every(Number.isSafeInteger) && client[0] > 0 && client[1] >= 1080,
      'Missing or unsupported client dimensions: ' + file);
    const image = fs.readFileSync(path.resolve(__dirname, '../fixtures', file));
    assert.equal(createHash('sha256').update(image).digest('hex'), sha256, 'Review changed fixture: ' + file);
    files.add(file);
  }
  assert.deepEqual(files, new Set(['25cq-helm.png', '25cq-pants.png', 'blacksmith-salvage.png',
    'spirit-brazier.png', 'paragon/root.jpg', 'war-plans.png']), 'Review the set of input files');
}

function run(executable, profile) {
  assert.ok(['--packaged', '--contribution'].includes(profile), 'Specify a test profile');
  const invoke = args => execFileSync(executable, args, {
    cwd: path.resolve(__dirname, '../../src/overlay'), windowsHide: true, encoding: 'utf8',
    maxBuffer: 8 * 1024 * 1024,
  });
  const cases = require('./release-cases.json');
  review(cases, list(invoke(['--list', '--format', 'terse'])),
    list(invoke(['--list', '--ignored', '--format', 'terse'])));
  verifyOriginals(require('./release-originals.json'));
  for (const category of pending) {
    console.log('Deferred input review (' + category + '): ' + cases[category].length);
    for (const name of cases[category]) console.log('  ' + name);
  }
  // Keep exact filters well below the Windows command line length limit.
  function execute(names, flags = []) {
    for (let i = 0; i < names.length; i += 80) {
      const batch = names.slice(i, i + 80);
      const output = invoke(['--exact', '--test-threads=1', '--color=never', ...flags, ...batch]);
      process.stdout.write(output);
      assert.ok(output.includes('test result: ok. ' + batch.length + ' passed; 0 failed; 0 ignored;'),
        'Not all reviewed tests ran');
    }
  }
  execute(cases.logic);
  execute(cases.originals);
  if (profile === '--packaged') execute([ocr], ['--ignored']);
  const summary = [
    '### Overlay checks',
    '- Logic and resources passed: ' + cases.logic.length,
    '- Original-frame checks passed: ' + cases.originals.length,
    '- Packaged OCR: ' + (profile === '--packaged' ? 'passed' : 'release only'),
    '- Pending input review, not counted as passes: ' + pending.map(k => k + ' ' + cases[k].length).join(', '),
  ].join('\n') + '\n';
  console.log(summary);
  if (process.env.GITHUB_STEP_SUMMARY) fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, summary);
}

module.exports = {list, review, verifyOriginals, ocr};
if (require.main === module) run(process.argv[2], process.argv[3]);
