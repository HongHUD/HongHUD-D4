'use strict';
// Compare verified original-frame replays. The denominator is the manually
// reviewed set, including any node for which the reader abstained.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const {createHash} = require('node:crypto');
const expected = require('../baselines/phase3-skill-badges.json');
const args = process.argv.slice(2);
assert(args.length && args.length % 2 === 0, 'Provide <manifest.json> <results.jsonl> pairs');
const byId = new Map(expected.map(row => [row.id, row]));
const seen = new Set();
const unknown = [];
let matched = 0;
for (let i = 0; i < args.length; i += 2) {
  const manifest = JSON.parse(fs.readFileSync(args[i], 'utf8'));
  const results = fs.readFileSync(args[i + 1], 'utf8').trim().split(/\r?\n/).map(s => JSON.parse(s));
  assert.deepEqual(results.map(r => r.id), manifest.map(r => r.id), 'Mismatched replay order');
  for (const [j, input] of manifest.entries()) {
    const ref = byId.get(input.id);
    if (!ref) continue;
    const {id, client, sha256} = ref;
    assert(!seen.has(sha256), 'Repeated original ' + id);
    assert.equal(createHash('sha256').update(fs.readFileSync(input.path)).digest('hex'), sha256, id);
    seen.add(sha256);
    assert.deepEqual(input.client, client, id);
    assert.deepEqual(results[j].size, client.slice(2), id);
    const {drawn} = results[j];
    assert(input.check_tree && drawn?.locked && Array.isArray(drawn.badges), 'Missing tree ' + id);
    for (const [skill, value] of Object.entries(ref.badges)) {
      const key = id + '/' + skill;
      const hits = drawn.badges.filter(b => b.id === Number(skill));
      assert.equal(hits.length, 1, 'Missing or duplicate node ' + key);
      const {displayed, bonus} = hits[0];
      if (displayed === null && bonus === null) unknown.push(key);
      else {
        assert.deepEqual([displayed, bonus], value, key);
        matched++;
      }
    }
  }
}
assert.equal(seen.size, expected.length, 'Incomplete source set');
console.log(JSON.stringify({originals: seen.size, matched, unknown}, null, 2));
// A known unread result may improve. Do not trade a confirmed read for one
// elsewhere, or treat a missing digit as zero.
const pending = new Set(['270/474', '624/474', '271/474', '625/474', '271/482', '625/482',
  '362/474', '623/474', 'live12/474', 'live13/474', 'final-5/474', 'final-6/474']);
for (const key of unknown) assert(pending.has(key), 'Lost a confirmed reading ' + key);
