// Copy the active desktop snapshot before the original assistant exits.
// Keep the original bytes. Never mix sessions or rewrite a card's revision.
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');

const [selection, work, mode] = process.argv.slice(2);
assert(selection && work && (!mode || mode === '--selection-only'),
  'copy-session.cjs <selection.json> <capture-work> [--selection-only]');
assert.equal(path.basename(selection), 'selection.json');
const dest = path.join(work, 'session');
assert.equal(fs.readdirSync(dest).length, 0, 'Use a new, empty capture session');
const raw = fs.readFileSync(selection);
const { revision, variant, build, session_id } = JSON.parse(raw);
if (session_id != null) {
  assert(typeof session_id === 'string' && /^[0-9a-f]{32}$/.test(session_id) && !/^0+$/.test(session_id),
    'Invalid launch identity');
}
assert(Number.isSafeInteger(revision) && Number.isSafeInteger(variant) && variant >= 0);
const current = build.variants[variant];
assert(current, 'Missing active variant');
const gear = current.gearAffixes ?? [];
assert(Array.isArray(gear));
const files = [];
if (!mode) {
  for (let i = 0; i < Math.min(32, gear.length); i++) {
    const name = 'target-' + i + '.card';
    const bytes = fs.readFileSync(path.join(path.dirname(selection), name));
    const card = JSON.parse(bytes);
    if (session_id != null) assert.equal(card.session_id, session_id, 'Wrong launch for ' + name);
    assert(card.revision === revision && card.variant === variant && card.index === i &&
      card.slot === gear[i].slot, 'Stale or mismatched ' + name);
    assert(bytes.length <= 128 * 1024 && Array.isArray(card.rows) && card.rows.length <= 64 &&
      card.rows.some(row => row.kind === 'title'), 'Invalid ' + name);
    files.push([name, bytes]);
  }
}
assert(raw.equals(fs.readFileSync(selection)), 'Desktop selection changed during copy');
for (const [name, bytes] of files) fs.writeFileSync(path.join(dest, name), bytes, { flag: 'wx' });
fs.writeFileSync(path.join(dest, 'selection.json'), raw, { flag: 'wx' });
console.log('Copied active selection and ' + files.length + ' native target cards.');
