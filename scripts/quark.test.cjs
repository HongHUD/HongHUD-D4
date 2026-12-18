const { test } = require('node:test');
const assert = require('node:assert/strict');
const { verifyManifest, uniqueFolder, missing, verifyFiles } = require('./sync-quark.cjs');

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
test('reject unsigned release data before using the version in a URL', () => {
  const payload = Buffer.from('{"version":"v1.2.3"}').toString('base64');
  assert.throws(() => verifyManifest(JSON.stringify({payload, signature: 'AAAA'})), /signature/);
});
