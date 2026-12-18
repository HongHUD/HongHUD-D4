const { test } = require('node:test');
const assert = require('node:assert/strict');
const { randomBytes } = require('node:crypto');
const { seal, open } = require('./quark-state.cjs');
const { uniqueFolder, missing, verifyFiles } = require('./sync-quark.cjs');

test('a retry sends only missing items, and never overwrites conflicts', () => {
  const files = [{name: 'build.zip.sha256', size: 100}, {name: 'build.zip', size: 200}];
  const remote = files.map(({name, size}) => ({filename: name, size}));
  assert.deepEqual(missing([], files), files);
  assert.deepEqual(missing(remote.slice(0, 1), files), files.slice(1));
  assert.deepEqual(missing(remote, files), []);
  assert.throws(() => missing([...remote, ...remote], files), /Conflict/);
  assert.throws(() => missing([{...remote[0], size: 10}], files), /Conflict/);
});
test('reject ambiguous or missing directories', () => {
  const folder = {filename: '洪哥暗黑4助手-HongHUD', fid: '1', file_type: '0'};
  assert.equal(uniqueFolder([folder]), '1');
  assert.throws(() => uniqueFolder([]));
  assert.throws(() => uniqueFolder([folder, folder]));
});
test('non-stable and invalid tags never reach storage', () => {
  for (const tag of ['main', 'v1.2.3-beta', '../release', 'v1.2.3+4'])
    assert.throws(() => verifyFiles('.', tag), /stable/);
});
test('OAuth state encryption rejects tampering and key mismatch', () => {
  const key = randomBytes(32);
  const data = randomBytes(96);
  const blob = seal(key, data);
  assert.deepEqual(open(key, blob), data);
  assert.throws(() => open(randomBytes(32), blob));
  blob[29] ^= 1;
  assert.throws(() => open(key, blob));
});
