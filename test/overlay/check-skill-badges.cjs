'use strict';
// Compare verified original-frame replays. The denominator is the manually
// reviewed set, including any node for which the reader abstained.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const {createHash} = require('node:crypto');
const original = require('../baselines/phase3-skill-badges.json');
const args = process.argv.slice(2);
const second = args[0] === '--phase6-second';
const checkProgress = second || args[0] === '--phase6';
if (checkProgress) args.shift();
const added = checkProgress ? require('../baselines/phase6-skill-badges.json') : [];
// A different plan makes additional nodes eligible for inspection. Use the
// original manual values for shared nodes regardless of the requested ranks.
function secondTargets(file) {
  const bytes = fs.readFileSync(file);
  assert.equal(createHash('sha256').update(bytes).digest('hex'),
    require('../baselines/phase6-panels.json').secondSelectionSha256, 'Wrong second selection');
  const {build, variant} = JSON.parse(bytes);
  const ids = new Set(build.variants[variant].nodes.map(n => n.id));
  return added.map(row => {
    const all = {...row.badges, ...row.additional};
    const badges = Object.fromEntries(Object.entries(all).filter(([id]) => ids.has(Number(id))));
    return {...row, badges};
  }).filter(r => Object.keys(r.badges).length);
}
const expected = second ? secondTargets(args.shift()) : [...original, ...added];
assert(args.length && args.length % 2 === 0, 'Provide <manifest.json> <results.jsonl> pairs');
const byId = new Map(expected.map(row => [row.id, row]));
assert.equal(byId.size, expected.length, 'Duplicate reference ID');
const seen = new Set();
const unknown = [];
let matched = 0;
let unconfirmed = 0;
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
    if (second) {
      for (const skill of ref.investmentUnknown) {
        const hits = drawn.progress.filter(p => p.id === skill);
        assert.equal(hits.length, 1, id);
        const [p] = hits;
        assert.ok(p.visible && p.located && p.spent === null && p.at_least_one === false, id + '/' + skill);
        unconfirmed++;
      }
    }
    for (const [skill, value] of Object.entries(ref.badges)) {
      const key = id + '/' + skill;
      const hits = drawn.badges.filter(b => b.id === Number(skill));
      assert.equal(hits.length, 1, 'Missing or duplicate node ' + key);
      const {displayed, bonus} = hits[0];
      if (checkProgress) {
        // These originals do not establish an item contribution. The blue
        // total, even when legible, cannot stand in for a paid rank.
        const evidence = drawn.progress.filter(p => p.id === Number(skill));
        assert.equal(evidence.length, 1, key);
        const p = evidence[0];
        assert.ok(p.located && p.visible && p.at_least_one === false, key);
        assert.equal(p.spent, bonus ? null : displayed, key);
      }
      if (displayed === null && bonus === null) unknown.push(key);
      else {
        assert.deepEqual([displayed, bonus], value, key);
        matched++;
      }
    }
  }
}
assert.equal(seen.size, expected.length, 'Incomplete source set');
const summarize = refs => {
  const count = refs.reduce((n, ref) => n + Object.keys(ref.badges).length, 0);
  const pending = unknown.filter(key => refs.some(ref => key.startsWith(ref.id + '/')));
  return {originals:refs.length, count, matched:count - pending.length, unknown:pending};
};
const detail = checkProgress && !second ? {phase3:summarize(original), phase6:summarize(added)} : {};
if (second) {
  assert.equal(matched, 5, 'Expected three common and two additional badges');
  assert.equal(unconfirmed, 4, 'Missing unknown-investment checks');
  detail.investmentUnknown = unconfirmed;
}
console.log(JSON.stringify({originals: seen.size, matched, unknown, ...detail}, null, 2));
// A known unread result may improve. Do not trade a confirmed read for one
// elsewhere, or treat a missing digit as zero.
const pending = new Set(checkProgress ? ['271/482', '625/482'] :
  ['270/474', '624/474', '271/474', '625/474', '271/482', '625/482',
  '362/474', '623/474', 'live12/474', 'live13/474', 'final-5/474', 'final-6/474']);
for (const key of unknown) assert(pending.has(key), 'Lost a confirmed reading ' + key);
