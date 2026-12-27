const test = require('node:test');
const assert = require('node:assert/strict');
const {list, review, verifyOriginals, ocr} = require('./check-release.cjs');
const cases = require('./release-cases.json');
const originals = require('./release-originals.json');

const regular = Object.values(cases).flat();
const all = [...regular, ocr];

test('the compiled test inventory must match the reviewed categories exactly', () => {
  assert.deepEqual(list('a::b: test\r\nc::d: test\r\n'), ['a::b', 'c::d']);
  assert.throws(() => list('unexpected output'), /Unexpected test listing/);
  review(cases, all, [ocr]);
  assert.throws(() => review(cases, [...all, 'new::case'], [ocr]), /Review new tests/);
  assert.throws(() => review(cases, all.slice(1), [ocr]), /Unknown, ignored or duplicate/);
  assert.throws(() => review(cases, all, [ocr, cases.originals[0]]), /Unknown, ignored or duplicate/);
  assert.throws(() => review({...cases, mixed: [...cases.mixed, cases.logic[0]]}, all, [ocr]), /duplicate/);
  assert.throws(() => review(cases, regular, []), /Missing packaged OCR/);
});

test('release inputs require verified source, client dimensions and the reviewed file digest', () => {
  verifyOriginals(originals);
  const changed = fields => [{...originals[0], ...fields}, ...originals.slice(1)];
  assert.throws(() => verifyOriginals(changed({source: ''})), /Missing source/);
  assert.throws(() => verifyOriginals(changed({client: [1920, 1079]})), /unsupported client/);
  assert.throws(() => verifyOriginals(changed({sha256: '0'.repeat(64)})), /changed fixture/);
  assert.throws(() => verifyOriginals(originals.slice(1)), /set of input files/);
});
